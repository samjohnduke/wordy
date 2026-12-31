import type { EditorState } from "prosemirror-state";
import { exporter, saveFile } from "./exporter";
import type { Workspace } from "./workspace";

/** The selection, or else the paragraph the caret is in. */
export function snippetText({ doc, selection }: EditorState): string {
  const { from, to, empty, $from } = selection;
  return (empty ? $from.parent.textContent : doc.textBetween(from, to, "\n")).trim();
}

const two = (value: number) => String(value).padStart(2, "0");
const stamp = (at: Date) =>
  `${at.getFullYear()}${two(at.getMonth() + 1)}${two(at.getDate())}` +
  `-${two(at.getHours())}${two(at.getMinutes())}${two(at.getSeconds())}`;

export function makePicture(workspace: Workspace, wide: boolean, dark: boolean) {
  const { editor, store } = workspace;
  const text = editor && snippetText(editor.view.state);
  if (!text) return workspace.notify("Select some text first.");
  const { title, author } = store.project.bookDetails;
  const attribution = [title || store.snapshot.name, author].filter(Boolean).join(" · ");
  workspace.notify("Making the picture…");
  return workspace.attempt(async () => {
    const picture = exporter
      .picture(text, attribution, wide, dark)
      .then((bytes) => new Blob([bytes as BlobPart], { type: "image/png" }));
    const copied = copy(picture);
    saveFile(await picture, `snippet-${stamp(new Date())}.png`);
    workspace.notify(
      (await copied)
        ? "Picture copied, and saved with your downloads."
        : "Picture saved with your downloads.",
    );
  });
}

/** Asks straight away, because a browser only lets a page copy right after a click. */
async function copy(picture: Promise<Blob>): Promise<boolean> {
  try {
    await navigator.clipboard.write([new ClipboardItem({ "image/png": picture })]);
    return true;
  } catch (error) {
    console.warn("Couldn’t copy the picture", error);
    return false;
  }
}

export const PICTURES = [
  { label: "Square, light", wide: false, dark: false },
  { label: "Square, dark", wide: false, dark: true },
  { label: "Wide, light", wide: true, dark: false },
  { label: "Wide, dark", wide: true, dark: true },
];
