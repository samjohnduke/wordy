import { type DragEvent, type KeyboardEvent, useEffect, useMemo, useRef, useState } from "react";
import {
  isContainer,
  type Kind,
  KIND_LABELS,
  type NodeId,
  type Space,
  SPACE_LABELS,
  templateById,
  TEMPLATES,
} from "../doc/schema";
import { snippet } from "../doc/words";
import { queryPattern } from "../editor/annotations";
import {
  canBeUntitled,
  descend,
  displayTitle,
  fullTitle,
  isPageChapter,
  openedBy,
  type Outline,
  type OutlineNode,
  unfoldTo,
} from "../app/outline";
import { canHold, createItem } from "../app/create";
import { scenesNaming } from "../app/mentions";
import { readStored, store as remember } from "../app/prefs";
import { searchProject } from "../app/search";
import {
  useCanWrite,
  useProjectStore,
  useSnapshot,
  useWorkspace,
  useWorkspaceState,
} from "./hooks";
import { ENTITY_ICONS, Icon, IconButton, Menu, type MenuItem, number } from "./kit";
import { SettingsNav } from "./settings-nav";

export function totalWords(outline: Outline, words: ReadonlyMap<NodeId, number>, id: NodeId) {
  let sum = words.get(id) ?? 0;
  for (const node of descend(outline, id)) sum += words.get(node.id) ?? 0;
  return sum;
}

const NEW_KINDS: Record<Space, Kind[]> = {
  manuscript: ["chapter", "scene", "act"],
  world: ["entity", "folder"],
  notes: ["note", "folder"],
};

const EMPTY: Record<Space, string> = {
  manuscript: "Chapters and scenes will line up here.",
  world: "The people, places and things in your story.",
  notes: "Research, ideas and anything that isn’t the story itself.",
};

export function Sidebar() {
  const section = useWorkspaceState((state) => state.section);
  const inSettings = useWorkspaceState((state) => state.view === "settings");
  if (inSettings)
    return (
      <nav className="sidebar" aria-label="Settings">
        <div className="sidebar-head">
          <h2>Settings</h2>
        </div>
        <SettingsNav />
      </nav>
    );
  return (
    <nav className="sidebar" aria-label={section === "search" ? "Search" : SPACE_LABELS[section]}>
      {section === "search" ? <Search /> : <SpaceTree key={section} space={section} />}
    </nav>
  );
}

function SpaceTree({ space }: { space: Space }) {
  const workspace = useWorkspace();
  const store = useProjectStore();
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const canWrite = useCanWrite();
  const key = `wordy-closed-${store.id}`;
  const [closed, setClosed] = useState<ReadonlySet<NodeId>>(
    () => new Set(readStored<NodeId[]>(key, [])),
  );
  const [renaming, setRenaming] = useState<NodeId>();
  const root = outline.roots[space];
  const trash = outline.trash[space];
  const trashed = (trash && outline.nodes.get(trash)?.children) || [];

  const fold = (next: ReadonlySet<NodeId>) => {
    setClosed(next);
    remember(key, [...next]);
  };
  const toggle = (id: NodeId, open = closed.has(id)) => {
    const next = new Set(closed);
    if (open) next.delete(id);
    else next.add(id);
    fold(next);
  };

  const view = useWorkspaceState((state) => state.view) as NodeId;
  const opened = outline.nodes.get(view);
  const here = opened?.space === space && !opened.trashed;
  const tree = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!here) {
      if (!opened) workspace.revealed = undefined;
      return;
    }
    // Only when another item opens, so folding it away afterwards holds.
    if (workspace.revealed !== view) {
      workspace.revealed = view;
      const next = unfoldTo(store.snapshot.outline, closed, view);
      if (next !== closed) fold(next);
    }
    const frame = requestAnimationFrame(() =>
      tree.current?.querySelector(".row[data-current]")?.scrollIntoView({ block: "nearest" }),
    );
    return () => cancelAnimationFrame(frame);
  }, [view, here]);

  const naming = useWorkspaceState((state) => state.mentions);
  const named = space === "manuscript" && naming ? outline.nodes.get(naming) : undefined;
  const words = useSnapshot((snapshot) => snapshot.words);
  const shown = useMemo(
    () => (named ? scenesNaming(store, outline, named.id) : undefined),
    // `words` changes whenever text does.
    [named, outline, words, store],
  );

  const rows = (parent: NodeId | undefined, depth: number): React.ReactNode =>
    (parent && outline.nodes.get(parent)?.children)?.map((id) => {
      const node = outline.nodes.get(id);
      if (!node || (shown && !shown.has(id))) return null;
      const open = !closed.has(id) || shown !== undefined;
      return (
        <li key={id} role="none">
          <Row
            node={node}
            depth={depth}
            open={open}
            onToggle={toggle}
            renaming={renaming === id}
            setRenaming={setRenaming}
          />
          {open && node.children.length > 0 && !isPageChapter(outline, node) && (
            <ul role="group">{rows(id, depth + 1)}</ul>
          )}
        </li>
      );
    });

  const kinds: MenuItem[] = NEW_KINDS[space].flatMap((kind) =>
    kind === "entity"
      ? TEMPLATES.map(({ id, label }) => ({
          label,
          run: () => createItem(workspace, space, kind, id),
        }))
      : { label: KIND_LABELS[kind], run: () => createItem(workspace, space, kind) },
  );
  return (
    <>
      <div className="sidebar-head">
        <h2>{SPACE_LABELS[space]}</h2>
        {canWrite && (
          <Menu label="New item" items={kinds}>
            <Icon name="plus" />
          </Menu>
        )}
      </div>
      {named && (
        <p className="only">
          <span>Mentions {named.title}</span>
          <IconButton
            icon="close"
            label="Show the whole book again"
            onClick={() => workspace.set({ mentions: undefined })}
          />
        </p>
      )}
      <div
        ref={tree}
        className="tree"
        onDragOver={(event) => {
          if (dragged) event.preventDefault();
        }}
        onDrop={() => {
          if (dragged && root && outline.nodes.get(dragged)?.space === space)
            workspace.move(dragged, root, "inside");
        }}
      >
        <ul role="tree" aria-label={SPACE_LABELS[space]} onKeyDown={moveFocus}>
          {rows(root, 0)}
        </ul>
        {!outline.nodes.get(root!)?.children.length && (
          <div className="tree-empty">
            <p className="quiet">{EMPTY[space]}</p>
            {canWrite &&
              kinds.slice(0, space === "manuscript" ? 1 : 2).map(({ label, run }) => (
                <button key={label} type="button" className="button" onClick={run}>
                  New {label.toLowerCase()}
                </button>
              ))}
          </div>
        )}
        {named && shown?.size === 0 && (
          <p className="quiet">Nothing in the book mentions {named.title} yet.</p>
        )}
        {trashed.length > 0 && !named && (
          <details className="trash">
            <summary>Trash ({trashed.length})</summary>
            <ul>{rows(trash, 0)}</ul>
          </details>
        )}
      </div>
    </>
  );
}

function moveFocus(event: KeyboardEvent<HTMLElement>) {
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  const rows = [...event.currentTarget.querySelectorAll<HTMLElement>("[role=treeitem]")];
  const at = rows.indexOf(document.activeElement as HTMLElement);
  if (at < 0) return;
  event.preventDefault();
  rows[at + (event.key === "ArrowDown" ? 1 : -1)]?.focus();
}

const DOUBLE_CLICK_MS = 250;

let dragged: NodeId | undefined;
type Drop = "before" | "after" | "inside";

function dropPlace(event: DragEvent, container: boolean): Drop {
  const box = event.currentTarget.getBoundingClientRect();
  const at = (event.clientY - box.top) / box.height;
  if (container && at > 0.25 && at < 0.75) return "inside";
  return at < 0.5 ? "before" : "after";
}

function Row({
  node,
  depth,
  open,
  onToggle,
  renaming,
  setRenaming,
}: {
  node: OutlineNode;
  depth: number;
  open: boolean;
  onToggle: (id: NodeId, open?: boolean) => void;
  renaming: boolean;
  setRenaming: (id: NodeId | undefined) => void;
}) {
  const { id } = node;
  const workspace = useWorkspace();
  const store = useProjectStore();
  const { project } = store;
  const canWrite = useCanWrite();
  const page = useSnapshot((snapshot) => isPageChapter(snapshot.outline, node));
  const title = useSnapshot((snapshot) => displayTitle(snapshot.outline, node));
  const opens = useSnapshot((snapshot) => openedBy(snapshot.outline, id));
  const current = useWorkspaceState((state) => state.view === opens);
  const words = useSnapshot((snapshot) => totalWords(snapshot.outline, snapshot.words, id));
  const [drop, setDrop] = useState<Drop>();
  const container = isContainer(node.kind) && !page;
  const canRename = canWrite && !node.trashed;
  const opening = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(opening.current), []);

  const items = (): (MenuItem | "divider")[] => {
    if (node.trashed)
      return [
        { label: "Restore", run: () => workspace.restore(id) },
        {
          label: "Delete permanently…",
          danger: true,
          run: () => workspace.set({ dialog: { type: "delete", node: id } }),
        },
      ];
    const siblings = store.snapshot.outline.nodes.get(node.parent!)?.children ?? [];
    const at = siblings.indexOf(id);
    return [
      ...(node.kind === "chapter"
        ? ([{ label: "Add scene", run: () => workspace.addScene(id) }, "divider"] as const)
        : []),
      { label: "Rename", run: () => setRenaming(id) },
      { label: "Duplicate", run: () => workspace.duplicate(id) },
      {
        label: "Move up",
        disabled: at <= 0,
        run: () => workspace.move(id, siblings[at - 1]!, "before"),
      },
      {
        label: "Move down",
        disabled: at >= siblings.length - 1,
        run: () => workspace.move(id, siblings[at + 1]!, "after"),
      },
      ...(node.space === "manuscript"
        ? ([
            "divider",
            {
              label: node.included ? "Leave out of the book" : "Include in the book",
              run: () => workspace.setIncluded(id, !node.included),
            },
          ] as const)
        : []),
      "divider",
      { label: "Move to trash", danger: true, run: () => workspace.trash(id) },
    ];
  };

  const rename = (text: string) => {
    setRenaming(undefined);
    const next = text.trim();
    if (next === node.title) return;
    if (!next && !canBeUntitled(store.snapshot.outline, node)) return;
    store.rename(id, next);
    workspace.renamed(id, node.title);
  };

  return (
    <div
      className="row"
      role="treeitem"
      tabIndex={current ? 0 : -1}
      aria-level={depth + 1}
      aria-selected={current}
      aria-expanded={container ? open : undefined}
      data-current={current || undefined}
      data-out={!node.included || undefined}
      data-drop={drop}
      style={{ paddingLeft: 8 + depth * 14 }}
      draggable={canWrite && !renaming && !node.trashed}
      onClick={() => {
        clearTimeout(opening.current);
        if (!canRename) return workspace.open(id);
        const { heading } = workspace;
        opening.current = setTimeout(() => {
          if (workspace.heading === heading) workspace.open(id);
        }, DOUBLE_CLICK_MS);
      }}
      onDoubleClick={() => {
        clearTimeout(opening.current);
        if (canRename) setRenaming(id);
      }}
      onKeyDown={(event) => {
        if (event.target !== event.currentTarget) return;
        if (event.key === "Enter") workspace.open(id);
        else if (event.key === "F2" && canWrite) setRenaming(id);
        else if (event.key === "ArrowRight" && container) onToggle(id, true);
        else if (event.key === "ArrowLeft" && container) onToggle(id, false);
        else if ((event.key === "Delete" || event.key === "Backspace") && canRename) {
          const rows = [...document.querySelectorAll<HTMLElement>(".tree [role=treeitem]")];
          const next = rows[rows.indexOf(event.currentTarget) + 1] ?? rows.at(-2);
          workspace.trash(id);
          next?.focus();
        } else if (event.key === "Escape") workspace.editor?.view.focus();
      }}
      onDragStart={(event) => {
        dragged = id;
        event.dataTransfer.effectAllowed = "move";
        event.dataTransfer.setData("text/plain", title);
      }}
      onDragEnd={() => {
        dragged = undefined;
      }}
      onDragOver={(event) => {
        if (!dragged || project.isWithin(id, dragged)) return;
        const moving = store.snapshot.outline.nodes.get(dragged);
        if (moving?.space !== node.space) return;
        event.preventDefault();
        event.stopPropagation();
        setDrop(dropPlace(event, canHold(node, moving.kind)));
      }}
      onDragLeave={() => setDrop(undefined)}
      onDrop={(event) => {
        event.preventDefault();
        event.stopPropagation();
        if (dragged && drop) workspace.move(dragged, id, drop);
        if (page && drop === "inside") onToggle(id, true);
        setDrop(undefined);
      }}
    >
      {container ? (
        <button
          type="button"
          className="twist"
          tabIndex={-1}
          aria-label={open ? "Collapse" : "Expand"}
          data-open={open || undefined}
          onClick={(event) => {
            event.stopPropagation();
            onToggle(id);
          }}
        >
          <Icon name="chevron" />
        </button>
      ) : node.kind === "entity" ? (
        <span className="entity-type">
          <Icon name={ENTITY_ICONS[templateById(node.template).id]!} />
        </span>
      ) : (
        <span className="untwisted" />
      )}
      {renaming ? (
        <input
          autoFocus
          defaultValue={node.title}
          placeholder={title}
          aria-label="New name"
          onFocus={(event) => event.target.select()}
          onClick={(event) => event.stopPropagation()}
          onBlur={(event) => rename(event.target.value)}
          onKeyDown={(event) => {
            event.stopPropagation();
            if (event.key === "Enter") event.currentTarget.blur();
            if (event.key === "Escape") setRenaming(undefined);
          }}
        />
      ) : (
        <span className="name">{title}</span>
      )}
      {node.space === "manuscript" && words > 0 && <small>{number.format(words)}</small>}
      {canWrite && (
        <Menu label={`Actions for ${title}`} items={items}>
          <Icon name="more" />
        </Menu>
      )}
    </div>
  );
}

const MAX_PER_NODE = 5;

function Search() {
  const workspace = useWorkspace();
  const store = useProjectStore();
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const words = useSnapshot((snapshot) => snapshot.words);
  const [text, setText] = useState("");
  const results = useMemo(() => {
    const pattern = text.trim().length > 1 && queryPattern({ text: text.trim(), matchCase: false });
    if (!pattern) return undefined;
    return searchProject(outline, store.project, pattern);
    // `words` changes whenever text does.
  }, [text, outline, words, store]);
  return (
    <>
      <div className="sidebar-head">
        <h2>Search</h2>
      </div>
      <input
        type="search"
        className="filter"
        autoFocus
        value={text}
        placeholder="Search the project"
        aria-label="Search the project"
        onChange={(event) => setText(event.target.value.normalize("NFC"))}
      />
      <div className="tree results">
        {results?.length === 0 && <p className="quiet">No matches.</p>}
        {results?.map(({ node, body, hits, details }) => (
          <section key={node.id}>
            <button type="button" className="result-title" onClick={() => workspace.open(node.id)}>
              {fullTitle(outline, node)}
              {hits.length > 0 && <small>{hits.length}</small>}
            </button>
            {details.slice(0, MAX_PER_NODE).map(({ text, hit }, index) => (
              <button
                key={`detail-${index}`}
                type="button"
                className="result"
                onClick={() => workspace.open(node.id)}
              >
                {snippet(text, hit.index, hit.index + hit[0].length)}
              </button>
            ))}
            {hits.slice(0, MAX_PER_NODE).map((hit) => {
              const from = hit.index;
              const to = from + hit[0].length;
              return (
                <button
                  key={from}
                  type="button"
                  className="result"
                  onClick={() => workspace.open(node.id, { from, to })}
                >
                  {snippet(body, from, to)}
                </button>
              );
            })}
          </section>
        ))}
      </div>
    </>
  );
}
