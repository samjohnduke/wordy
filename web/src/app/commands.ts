import { selectAll } from "prosemirror-commands";
import type { Command as TextCommand } from "prosemirror-state";
import type { Block } from "../doc/schema";
import { stepMatch } from "../editor/annotations";
import {
  clearFormatting,
  insertSceneBreak,
  removeLink,
  setBlock,
  toggleFormat,
  toggleHighlight,
} from "../editor/commands";
import { createItem } from "./create";
import { editComment, startComment } from "./comments";
import { MAC } from "./keys";
import { prefs, switchLight } from "./prefs";
import { makePicture, PICTURES } from "./snippet";
import type { Workspace } from "./workspace";

export interface Command {
  group: string;
  label: string;
  /** Such as `Mod+Shift+F`. */
  keys?: string;
  /** Whether the text itself answers to `keys`, so nothing else should. */
  textKeys?: boolean;
  /** Not in the list of commands, only by its keys. */
  unlisted?: boolean;
  run: () => unknown;
}

export const REPLACE_KEYS = MAC ? "Mod+Alt+F" : "Mod+H";

/** Everything that can be done right now, for the command list and the shortcuts. */
export function commandsFor(workspace: Workspace): Command[] {
  const { editor, store } = workspace;
  const { canWrite } = store.room;
  const node = store.snapshot.outline.nodes.get(workspace.state.view as never);
  const writing = canWrite && editor !== undefined && !node?.trashed;

  const inText = (command: TextCommand) => () => {
    const view = workspace.editor?.view;
    if (!view) return;
    command(view.state, view.dispatch, view);
    view.focus();
  };
  const block = (label: string, value: Block, keys: string): Command => ({
    group: "Format",
    label,
    keys,
    textKeys: true,
    run: inText(setBlock(value)),
  });
  const show = (group: string, label: string, run: () => unknown, keys?: string): Command => ({
    group,
    label,
    keys,
    run,
  });

  const commands: Command[] = [
    {
      ...show("Go", "Open anything", () => workspace.set({ dialog: { type: "open" } }), "Mod+P"),
      unlisted: true,
    },
    show("Go", "Home", () => workspace.open("home"), "Mod+0"),
    show("Go", "Settings", () => workspace.open("settings"), "Mod+,"),
    show("Go", "Manuscript", () => workspace.showSection("manuscript")),
    show("Go", "World", () => workspace.showSection("world")),
    show("Go", "Notes", () => workspace.showSection("notes")),
    show("Go", "Next tab", () => workspace.stepTab(1)),
    show("Go", "Previous tab", () => workspace.stepTab(-1)),
    show("Go", "Close tab", () => workspace.closeOpenTab()),
    show("Go", "Next page in this list", () => workspace.stepPage(1), "Mod+Alt+↓"),
    show("Go", "Previous page in this list", () => workspace.stepPage(-1), "Mod+Alt+↑"),
    show("Go", "Focus the sidebar", () => workspace.focusSidebar(), "Mod+E"),
    show("View", "Show or hide the side panel", () => workspace.togglePanel(), "Mod+Shift+R"),
    show("View", "Keep something in view…", () => workspace.set({ dialog: { type: "reference" } })),
    show(
      "View",
      "Focus mode",
      () => workspace.set({ focus: !workspace.state.focus }),
      "Mod+Shift+D",
    ),
    show(
      "View",
      "Typewriter scrolling",
      () => prefs.set({ typewriter: !prefs.get().typewriter }),
      "Mod+Shift+Y",
    ),
    show("View", "Switch light or dark", switchLight, "Mod+Alt+T"),
    show("Project", "Search the project", () => workspace.showSection("search"), "Mod+Shift+F"),
    show("Project", "Save now", () => workspace.saveNow(), "Mod+S"),
    show("Project", "Export book…", () => workspace.openSettings("export")),
    show("Project", "New project…", () => workspace.leave("new")),
    show("Project", "Open project…", () => workspace.leave()),
  ];
  if (canWrite)
    commands.push(
      show("Project", "New chapter or page", () => createItem(workspace), "Mod+Alt+N"),
      show("Project", "Check spelling while typing", () =>
        store.project.setSpellcheck(!store.project.spellcheck),
      ),
      show("Edit", "Undo", () => workspace.undoAnywhere()),
      show("Edit", "Redo", () => workspace.redoAnywhere()),
    );
  if (editor)
    commands.push(
      show("Edit", "Find", () => workspace.set({ find: "find" }), "Mod+F"),
      show("Edit", "Next match", () => stepMatch(editor.view, 1), "Mod+G"),
      show("Edit", "Previous match", () => stepMatch(editor.view, -1), "Mod+Shift+G"),
      show("Edit", "Select all", inText(selectAll)),
      show("Notes", "Show or hide resolved comments", () => {
        workspace.showPanel("comments");
        workspace.set({ resolvedShown: !workspace.state.resolvedShown });
      }),
      show("Notes", "Show the card for the name at the cursor", () => workspace.nameCard?.()),
      ...PICTURES.map(({ label, wide, dark }) =>
        show("Picture", `Picture of the selection: ${label.toLowerCase()}`, () =>
          makePicture(workspace, wide, dark),
        ),
      ),
    );
  if (writing) {
    const text = (group: string, label: string, run: () => unknown, keys?: string): Command => ({
      ...show(group, label, run, keys),
      textKeys: true,
    });
    commands.push(
      show("Edit", "Find and replace", () => workspace.set({ find: "replace" }), REPLACE_KEYS),
      text("Format", "Bold", inText(toggleFormat("bold")), "Mod+B"),
      text("Format", "Italic", inText(toggleFormat("italic")), "Mod+I"),
      text("Format", "Underline", inText(toggleFormat("underline")), "Mod+U"),
      text("Format", "Highlight", inText(toggleHighlight), "Mod+Shift+H"),
      text("Format", "Clear formatting", inText(clearFormatting), "Mod+\\"),
      block("Paragraph", "p", "Mod+Alt+0"),
      block("Heading 1", "h1", "Mod+Alt+1"),
      block("Heading 2", "h2", "Mod+Alt+2"),
      block("Heading 3", "h3", "Mod+Alt+3"),
      block("Quote", "quote", "Mod+Alt+4"),
      text("Format", "Scene break", inText(insertSceneBreak), "Mod+Shift+Enter"),
      text("Notes", "Add comment", () => startComment(workspace), "Mod+Shift+M"),
      text("Notes", "Edit comment at the cursor", () => editComment(workspace), "Mod+Shift+E"),
      text("Notes", "Insert link", () => workspace.set({ dialog: { type: "link" } }), "Mod+K"),
      text("Notes", "Remove link", inText(removeLink), "Mod+Shift+L"),
    );
  }
  return commands;
}

const NAMED: Record<string, string> = {
  ",": "Comma",
  "↓": "ArrowDown",
  "↑": "ArrowUp",
};
/** `keys` as a keyboard event tells it. By `code`, because Alt changes what Mac keyboards type. */
function codeOf(keys: string): string {
  const parts = keys.split("+").slice(1);
  const key = parts.pop()!;
  const code = NAMED[key] ?? (/\d/.test(key) ? `Digit${key}` : `Key${key}`);
  const held = ["Alt", "Shift"].filter((name) => parts.includes(name));
  return [...held, code].join("+");
}

export function commandFor(workspace: Workspace, event: KeyboardEvent): Command | undefined {
  const held = `${event.altKey ? "Alt+" : ""}${event.shiftKey ? "Shift+" : ""}`;
  return commandsFor(workspace).find(
    ({ keys, textKeys }) => keys && !textKeys && codeOf(keys) === held + event.code,
  );
}
