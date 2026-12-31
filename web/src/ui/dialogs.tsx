import { type KeyboardEvent, useCallback, useMemo, useState } from "react";
import { commandsFor } from "../app/commands";
import { keys } from "../app/keys";
import { bestRank, matchRank } from "../app/match";
import {
  descend,
  displayTitle,
  isPageChapter,
  liveItems,
  type Outline,
  type OutlineNode,
  trail,
} from "../app/outline";
import type { Dialog } from "../app/workspace";
import { KIND_LABELS, type NodeId, SPACE_LABELS, templateById } from "../doc/schema";
import { setLink } from "../editor/commands";
import {
  useCanWrite,
  useProjectStore,
  useSnapshot,
  useWorkspace,
  useWorkspaceState,
} from "./hooks";
import { Modal, plural } from "./kit";

export function Dialogs() {
  const workspace = useWorkspace();
  const dialog = useWorkspaceState((state) => state.dialog);
  const close = () => workspace.set({ dialog: undefined });
  if (!dialog) return null;
  if (dialog.type === "open") return <Palette onClose={close} />;
  if (dialog.type === "reference")
    return (
      <PagePicker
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

interface Option {
  key: string;
  label: string;
  /** Said more quietly under the label. */
  detail?: string;
  keys?: string;
  run: () => unknown;
}

const MAX_SHOWN = 50;

const ranked = <T,>(all: Iterable<T>, rank: (one: T) => number) =>
  [...all]
    .map((one) => ({ one, rank: rank(one) }))
    .filter(({ rank }) => rank > 0)
    .sort((a, b) => b.rank - a.rank)
    .slice(0, MAX_SHOWN)
    .map(({ one }) => one);

function itemOptions(
  outline: Outline,
  text: string,
  onPick: (node: OutlineNode) => void,
  filter: (node: OutlineNode) => boolean = () => true,
): Option[] {
  const found = ranked([...liveItems(outline)].filter(filter), (node) =>
    bestRank(displayTitle(outline, node), node.aliases, text),
  );
  return found.map((node) => {
    const title = displayTitle(outline, node);
    const alias =
      matchRank(title, text) < 2
        ? node.aliases.find((name) => matchRank(name, text) > 1 && text.trim())
        : undefined;
    const kind =
      node.kind === "entity" ? templateById(node.template).label : KIND_LABELS[node.kind];
    const place = [SPACE_LABELS[node.space], ...trail(outline, node.id)].join(" › ");
    return {
      key: node.id,
      label: title,
      detail: `${alias ? `also ${alias} · ` : ""}${place} · ${kind}`,
      run: () => onPick(node),
    };
  });
}

function Palette({ onClose }: { onClose: () => void }) {
  const workspace = useWorkspace();
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const options = useCallback(
    (text: string): Option[] => {
      if (!text.startsWith(">"))
        return itemOptions(outline, text, (node) => workspace.open(node.id));
      const commands = commandsFor(workspace).filter(({ unlisted }) => !unlisted);
      return ranked(commands, ({ group, label }) =>
        Math.max(matchRank(label, text.slice(1)), matchRank(`${group} ${label}`, text.slice(1))),
      ).map(({ group, label, keys, run }) => ({ key: label, label, detail: group, keys, run }));
    },
    [workspace, outline],
  );
  return (
    <Picker
      title="Open"
      placeholder="Go to a page, or type > for commands"
      options={options}
      onClose={onClose}
    />
  );
}

function Picker({
  title,
  placeholder = title,
  options,
  onClose,
}: {
  title: string;
  placeholder?: string;
  options: (text: string) => Option[];
  onClose: () => void;
}) {
  const [text, setText] = useState("");
  const [at, setAt] = useState(0);
  const found = useMemo(() => options(text), [options, text]);
  const pick = (index: number) => {
    onClose();
    // After the dialog has given focus back.
    setTimeout(() => found[index]?.run());
  };
  const keyDown = (event: KeyboardEvent) => {
    const count = Math.max(found.length, 1);
    if (event.key === "ArrowDown") setAt((at + 1) % count);
    else if (event.key === "ArrowUp") setAt((at - 1 + count) % count);
    else if (event.key === "Enter" && found.length) pick(at);
    else return;
    event.preventDefault();
  };
  return (
    <Modal title={title} onClose={onClose} bare>
      <input
        autoFocus
        value={text}
        placeholder={placeholder}
        aria-label={title}
        role="combobox"
        aria-expanded
        aria-controls="picker"
        aria-activedescendant={found.length ? `pick-${at}` : undefined}
        onChange={(event) => {
          setText(event.target.value.normalize("NFC"));
          setAt(0);
        }}
        onKeyDown={keyDown}
      />
      <ul id="picker" role="listbox" aria-label={title}>
        {found.map(({ key, label, detail, keys: chord }, index) => (
          <li
            key={key}
            id={`pick-${index}`}
            role="option"
            aria-selected={index === at}
            ref={(row) => {
              if (index === at) row?.scrollIntoView({ block: "nearest" });
            }}
            onPointerMove={() => setAt(index)}
            onClick={() => pick(index)}
          >
            {label}
            {detail && <small>{detail}</small>}
            {chord && <kbd>{keys(chord)}</kbd>}
          </li>
        ))}
        {!found.length && <li className="quiet">Nothing matches.</li>}
      </ul>
    </Modal>
  );
}

function PagePicker({
  title,
  filter,
  onPick,
  onClose,
}: {
  title: string;
  filter?: (node: OutlineNode) => boolean;
  onPick: (node: OutlineNode) => void;
  onClose: () => void;
}) {
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const options = (text: string) => itemOptions(outline, text, onPick, filter);
  return <Picker title={title} options={options} onClose={onClose} />;
}

function LinkPicker({
  dialog: { range },
  onClose,
}: {
  dialog: Extract<Dialog, { type: "link" }>;
  onClose: () => void;
}) {
  const workspace = useWorkspace();
  const { project } = useProjectStore();
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const link = (id: OutlineNode["id"], title: string) => {
    const view = workspace.editor?.view;
    if (!view) return;
    // Someone else's edit may have moved the text while this was open.
    const opened =
      range && view.state.doc.textBetween(range.from, range.to) === "[[" ? range : undefined;
    setLink(id, title, opened)(view.state, view.dispatch);
    view.focus();
  };
  const create = (title: string) =>
    link(project.createNode(project.root("world")!, "entity", title), title);
  return (
    <Picker
      title="Link to"
      placeholder="Link to a character, place, chapter or note"
      options={(text) => {
        const found = itemOptions(outline, text, (node) =>
          link(node.id, displayTitle(outline, node)),
        );
        // People and places first: they are what most links are to.
        const [entities, others] = [true, false].map((wanted) =>
          found.filter(
            ({ key }) => (outline.nodes.get(key as NodeId)?.kind === "entity") === wanted,
          ),
        );
        const title = text.trim();
        const making: Option = {
          key: "create",
          label: `Create “${title}”`,
          detail: SPACE_LABELS.world,
          run: () => create(title),
        };
        return [...entities!, ...(title ? [making] : []), ...others!];
      }}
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
    <PagePicker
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
        {from} is in {where}. If you change it, Wordy saves a version first. If you keep it, Wordy
        still knows {from} means {to}.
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
  const holds = useSnapshot(({ outline }) =>
    node && !isPageChapter(outline, node) ? [...descend(outline, node.id)].length : 0,
  );
  const canWrite = useCanWrite();
  if (!node || !canWrite) return null;
  return (
    <Modal title={`Delete “${title}”?`} onClose={onClose}>
      <p>
        {holds > 0 && `The ${plural(holds, "item")} inside it ${holds === 1 ? "goes" : "go"} too. `}
        You can’t undo this, on any device.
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
