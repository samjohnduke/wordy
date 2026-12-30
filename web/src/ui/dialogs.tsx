import { type KeyboardEvent, useCallback, useMemo, useState } from "react";
import { displayTitle, isPageChapter, liveItems, type OutlineNode, trail } from "../app/outline";
import type { Dialog } from "../app/workspace";
import { KIND_LABELS, SPACE_LABELS, templateById } from "../doc/schema";
import { setLink } from "../editor/commands";
import {
  useCanWrite,
  useProjectStore,
  useSnapshot,
  useWorkspace,
  useWorkspaceState,
} from "./hooks";
import { Modal } from "./kit";

export function Dialogs() {
  const workspace = useWorkspace();
  const dialog = useWorkspaceState((state) => state.dialog);
  const close = () => workspace.set({ dialog: undefined });
  if (!dialog) return null;
  if (dialog.type === "open")
    return <Picker title="Open" onPick={(node) => workspace.open(node.id)} onClose={close} />;
  if (dialog.type === "reference")
    return (
      <Picker
        title="Keep in view"
        onPick={(node) => workspace.keepInView(node.id)}
        onClose={close}
      />
    );
  if (dialog.type === "link") return <LinkPicker dialog={dialog} onClose={close} />;
  if (dialog.type === "which") return <Which dialog={dialog} onClose={close} />;
  if (dialog.type === "renamed") return <Renamed dialog={dialog} onClose={close} />;
  return <Delete dialog={dialog} onClose={close} />;
}

const MAX_SHOWN = 50;

function Picker({
  title,
  filter = () => true,
  onPick,
  onCreate,
  onClose,
}: {
  title: string;
  filter?: (node: OutlineNode) => boolean;
  onPick: (node: OutlineNode) => void;
  onCreate?: (title: string) => void;
  onClose: () => void;
}) {
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const [text, setText] = useState("");
  const [at, setAt] = useState(0);
  const found = useMemo(() => {
    const want = text.trim().toLowerCase();
    return [...liveItems(outline)]
      .filter(filter)
      .map((node) => {
        const names = [displayTitle(outline, node), ...node.aliases].map((name) =>
          name.toLowerCase(),
        );
        const score = names.some((name) => name.startsWith(want))
          ? 0
          : names.some((name) => name.includes(want))
            ? 1
            : 2;
        return { node, score };
      })
      .filter(({ score }) => score < 2)
      .sort((a, b) => a.score - b.score)
      .slice(0, MAX_SHOWN)
      .map(({ node }) => node);
  }, [outline, text, filter]);
  const create = onCreate && text.trim() ? text.trim() : undefined;
  const count = found.length + (create ? 1 : 0);
  const pick = (index: number) => {
    onClose();
    const node = found[index];
    // After the dialog has given focus back.
    setTimeout(() => (node ? onPick(node) : create && onCreate!(create)));
  };
  const keys = (event: KeyboardEvent) => {
    if (event.key === "ArrowDown") setAt((at + 1) % Math.max(count, 1));
    else if (event.key === "ArrowUp") setAt((at - 1 + count) % Math.max(count, 1));
    else if (event.key === "Enter" && count) pick(at);
    else return;
    event.preventDefault();
  };
  return (
    <Modal title={title} onClose={onClose} bare>
      <input
        autoFocus
        value={text}
        placeholder={title}
        aria-label={title}
        role="combobox"
        aria-expanded
        aria-controls="picker"
        aria-activedescendant={count ? `pick-${at}` : undefined}
        onChange={(event) => {
          setText(event.target.value.normalize("NFC"));
          setAt(0);
        }}
        onKeyDown={keys}
      />
      <ul id="picker" role="listbox" aria-label={title}>
        {found.map((node, index) => (
          <li
            key={node.id}
            id={`pick-${index}`}
            role="option"
            aria-selected={index === at}
            ref={(row) => {
              if (index === at) row?.scrollIntoView({ block: "nearest" });
            }}
            onPointerMove={() => setAt(index)}
            onClick={() => pick(index)}
          >
            {displayTitle(outline, node)}
            <small>
              {[SPACE_LABELS[node.space], ...trail(outline, node.id)].join(" › ")} ·{" "}
              {node.kind === "entity" ? templateById(node.template).label : KIND_LABELS[node.kind]}
            </small>
          </li>
        ))}
        {create && (
          <li
            id={`pick-${found.length}`}
            role="option"
            aria-selected={at === found.length}
            onPointerMove={() => setAt(found.length)}
            onClick={() => pick(found.length)}
          >
            Create “{create}”
          </li>
        )}
        {!count && <li className="quiet">Nothing matches.</li>}
      </ul>
    </Modal>
  );
}

const isEntity = (node: OutlineNode) => node.kind === "entity";

function LinkPicker({
  dialog: { range },
  onClose,
}: {
  dialog: Extract<Dialog, { type: "link" }>;
  onClose: () => void;
}) {
  const workspace = useWorkspace();
  const { project } = useProjectStore();
  const link = (id: OutlineNode["id"], title: string) => {
    const view = workspace.editor?.view;
    if (!view) return;
    // Someone else's edit may have moved the text while this was open.
    const opened =
      range && view.state.doc.textBetween(range.from, range.to) === "[[" ? range : undefined;
    setLink(id, title, opened)(view.state, view.dispatch);
    view.focus();
  };
  return (
    <Picker
      title="Link to"
      filter={isEntity}
      onPick={(node) => link(node.id, node.title)}
      onCreate={(title) => link(project.createNode(project.root("world")!, "entity", title), title)}
      onClose={onClose}
    />
  );
}

function Which({
  dialog: { entities },
  onClose,
}: {
  dialog: Extract<Dialog, { type: "which" }>;
  onClose: () => void;
}) {
  const workspace = useWorkspace();
  const filter = useCallback((node: OutlineNode) => entities.includes(node.id), [entities]);
  return (
    <Picker
      title="Which one?"
      filter={filter}
      onPick={(node) => workspace.open(node.id)}
      onClose={onClose}
    />
  );
}

function Renamed({
  dialog: { entity, from, to, where },
  onClose,
}: {
  dialog: Extract<Dialog, { type: "renamed" }>;
  onClose: () => void;
}) {
  const store = useProjectStore();
  const keep = () => {
    if (store.room.canWrite && store.project.node(entity))
      store.project.edit(entity, (one) => one.addTo("aliases", from));
    onClose();
  };
  return (
    <Modal title={`Change ${from} to ${to} in your book?`} onClose={keep}>
      <p>
        {from} is in {where}. If you change it, Wordy saves a version of each one first. If you keep
        it, Wordy still knows {from} means {to}.
      </p>
      <footer>
        <button type="button" className="button" onClick={keep}>
          Keep {from}
        </button>
        <button
          type="button"
          className="button primary"
          onClick={() => {
            if (store.room.canWrite && store.project.node(entity))
              store.replaceName(entity, from, to);
            onClose();
          }}
        >
          Change
        </button>
      </footer>
    </Modal>
  );
}

function Delete({
  dialog: { node: id },
  onClose,
}: {
  dialog: Extract<Dialog, { type: "delete" }>;
  onClose: () => void;
}) {
  const workspace = useWorkspace();
  const node = useSnapshot((snapshot) => snapshot.outline.nodes.get(id));
  const title = useSnapshot(({ outline }) => node && displayTitle(outline, node));
  const holds = useSnapshot(
    ({ outline }) => !!node?.children.length && !isPageChapter(outline, node),
  );
  const canWrite = useCanWrite();
  if (!node || !canWrite) return null;
  return (
    <Modal title={`Delete “${title}”?`} onClose={onClose}>
      <p>
        {holds && "Everything inside it goes too. "}
        This can’t be undone, on any device.
      </p>
      <footer>
        <button type="button" className="button" autoFocus onClick={onClose}>
          Keep it
        </button>
        <button
          type="button"
          className="button danger"
          onClick={() => {
            onClose();
            workspace.deleteForever(id);
          }}
        >
          Delete permanently
        </button>
      </footer>
    </Modal>
  );
}
