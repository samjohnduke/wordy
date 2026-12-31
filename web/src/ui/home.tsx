import { createItem } from "../app/create";
import { descend, displayTitle, itemOf } from "../app/outline";
import { useCanWrite, useProjectStore, useSnapshot, useWorkspace } from "./hooks";
import { clothFor, plural, SavedInput } from "./kit";

export function Home() {
  const store = useProjectStore();
  const canWrite = useCanWrite();
  const name = useSnapshot((snapshot) => snapshot.name);
  const words = useSnapshot((snapshot) => snapshot.manuscriptWords);
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const items = [...descend(outline, outline.roots.manuscript)];
  const written = items.some((node) => node.kind === "scene");
  return (
    <div className="page-scroll home">
      <div className="binding cloth" data-cloth={clothFor(store.id)}>
        <SavedInput
          className="title"
          aria-label="Project name"
          value={name}
          required
          wraps
          readOnly={!canWrite}
          onSave={(next) => store.renameProject(next)}
        />
        {items.length > 0 && (
          <p className="length">{words === undefined ? "…" : plural(words, "word")}</p>
        )}
        {!written && canWrite && <FirstChapter />}
        {written && <Continue />}
      </div>
    </div>
  );
}

function FirstChapter() {
  const workspace = useWorkspace();
  return (
    <section className="lead">
      <h2>Start your first chapter</h2>
      <p>It opens on a blank page. You can add more chapters and scenes as you go.</p>
      <div className="actions">
        <button type="button" className="button primary" onClick={() => workspace.startWriting()}>
          Start writing
        </button>
        <button
          type="button"
          className="button"
          onClick={() => createItem(workspace, "world", "entity", "character")}
        >
          Add a character
        </button>
      </div>
    </section>
  );
}

const EXCERPT_LENGTH = 220;

function Continue() {
  const store = useProjectStore();
  const workspace = useWorkspace();
  const canWrite = useCanWrite();
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const scenes = [...descend(outline, outline.roots.manuscript)].filter(
    (node) => node.kind === "scene",
  );
  const scene = scenes.find((node) => node.id === workspace.lastText) ?? scenes[0];
  if (!scene) return null;
  const parent = outline.nodes.get(itemOf(outline, scene).parent!);
  const text = (store.project.node(scene.id)?.text ?? "").replace(/(?:\*{3}|\s)+/g, " ").trim();
  return (
    <section className="lead">
      {parent && parent.kind !== "root" && <p className="quiet">{displayTitle(outline, parent)}</p>}
      <h2>{displayTitle(outline, scene)}</h2>
      {text && (
        <p className="excerpt">
          {text.length > EXCERPT_LENGTH
            ? `…${text.slice(-EXCERPT_LENGTH).replace(/^\S*\s/, "")}`
            : text}
        </p>
      )}
      <div className="actions">
        <button type="button" className="button primary" onClick={() => workspace.open(scene.id)}>
          {!canWrite ? "Read the book" : text ? "Continue writing" : "Start writing"}
        </button>
      </div>
    </section>
  );
}
