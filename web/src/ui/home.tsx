import { descend } from "../app/outline";
import { useCanWrite, useProjectStore, useSnapshot, useWorkspace } from "./hooks";
import { clothFor, plural, SavedInput } from "./kit";
import { createItem } from "./sidebar";

export function Home() {
  const store = useProjectStore();
  const canWrite = useCanWrite();
  const name = useSnapshot((snapshot) => snapshot.name);
  const words = useSnapshot((snapshot) => snapshot.manuscriptWords);
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const started = [...descend(outline, outline.roots.manuscript)].length > 0;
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
        {started && <p className="length">{words === undefined ? "…" : plural(words, "word")}</p>}
        {!started && canWrite && <FirstScene />}
        {started && <Continue />}
      </div>
    </div>
  );
}

function FirstScene() {
  const workspace = useWorkspace();
  return (
    <section className="lead">
      <h2>Write your first scene</h2>
      <p>Your book starts here, with Chapter 1 and a blank scene.</p>
      <div className="actions">
        <button type="button" className="button primary" onClick={() => workspace.startWriting()}>
          Start writing
        </button>
        <button
          type="button"
          className="button"
          onClick={() => createItem(workspace, "manuscript", "chapter")}
        >
          Plan a chapter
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
  const parent = outline.nodes.get(scene.parent!);
  const text = (store.project.node(scene.id)?.text ?? "").replace(/(?:\*{3}|\s)+/g, " ").trim();
  return (
    <section className="lead">
      {parent && parent.kind !== "root" && <p className="quiet">{parent.title}</p>}
      <h2>{scene.title}</h2>
      {text && (
        <p className="excerpt">
          {text.length > EXCERPT_LENGTH
            ? `…${text.slice(-EXCERPT_LENGTH).replace(/^\S*\s/, "")}`
            : text}
        </p>
      )}
      <div className="actions">
        <button type="button" className="button primary" onClick={() => workspace.open(scene.id)}>
          {!canWrite ? "Read" : text ? "Continue writing" : "Start writing"}
        </button>
      </div>
    </section>
  );
}
