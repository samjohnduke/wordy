import type { Command } from "prosemirror-state";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { BLOCKS, type Block, hasBody, type NodeId } from "../doc/schema";
import { countWords } from "../doc/words";
import {
  replaceAllMatches,
  replaceMatch,
  searchState,
  setMatcher,
  setQuery,
  stepMatch,
} from "../editor/annotations";
import {
  activeMarks,
  addCommentMark,
  clearFormatting,
  FORMATS,
  type Format,
  insertSceneBreak,
  isHighlighted,
  markableRange,
  selectedParagraphs,
  setBlock,
  toggleFormat,
  toggleHighlight,
} from "../editor/commands";
import { schema } from "../editor/schema";
import { createEditor, type Editor } from "../editor/view";
import { withKeys } from "../app/keys";
import { prefs } from "../app/prefs";
import {
  canBeUntitled,
  displayTitle,
  fullTitle,
  itemOf,
  openedBy,
  type OutlineNode,
} from "../app/outline";
import { askAfterRename } from "../app/rename";
import { isPage, type Workspace } from "../app/workspace";
import {
  useCanWrite,
  usePrefs,
  useProjectStore,
  useSnapshot,
  useWorkspace,
  useWorkspaceState,
} from "./hooks";
import { Icon, IconButton, Menu, plural, SavedInput } from "./kit";
import { NameCard } from "./name-card";
import { createItem, totalWords } from "./sidebar";

export function NodePane({ id }: { id: NodeId }) {
  const node = useSnapshot((snapshot) => snapshot.outline.nodes.get(id));
  const workspace = useWorkspace();
  const store = useProjectStore();
  const canWrite = useCanWrite();
  const item = useSnapshot((snapshot) => node && itemOf(snapshot.outline, node));
  if (!node || !item || node.kind === "root" || node.kind === "trash")
    return (
      <div className="blank">
        <p>This item isn’t in the project. It may have been deleted on another device.</p>
        <button type="button" className="button" onClick={() => workspace.closeTab(id)}>
          Close tab
        </button>
      </div>
    );
  const writing = canWrite && !node.trashed;
  return (
    <>
      {hasBody(node.kind) && writing && <Toolbar node={id} />}
      {hasBody(node.kind) && <FindBar key={id} canWrite={writing} />}
      <div className="page-scroll">
        {node.trashed && (
          <p className="banner">
            This is in the trash.
            {canWrite && (
              <button type="button" onClick={() => store.project.restoreNode(item.id)}>
                Restore
              </button>
            )}
          </p>
        )}
        <article key={id} className="page">
          <Heading node={node} item={item} canWrite={writing} />
          {hasBody(node.kind) ? <Body node={node} canWrite={writing} /> : <Contents node={node} />}
        </article>
      </div>
    </>
  );
}

function Heading({
  node,
  item,
  canWrite,
}: {
  node: OutlineNode;
  item: OutlineNode;
  canWrite: boolean;
}) {
  const workspace = useWorkspace();
  const store = useProjectStore();
  const parent = useSnapshot((snapshot) => snapshot.outline.nodes.get(item.parent!));
  const title = useSnapshot((snapshot) => displayTitle(snapshot.outline, node));
  const untitled = useSnapshot((snapshot) => canBeUntitled(snapshot.outline, item));
  const renamed = (from: string, to: string) => askAfterRename(workspace, item.id, from, to);
  const header = useRef<HTMLElement>(null);
  useEffect(() => {
    if (!workspace.takeUnnamed(node.id)) return;
    const field = header.current?.querySelector<HTMLTextAreaElement>(".title");
    field?.focus();
    field?.select();
  }, [workspace, node.id]);
  return (
    <header className="heading" data-space={node.space} ref={header}>
      {node.space === "manuscript" && parent && parent.kind !== "root" && (
        <button type="button" className="within" onClick={() => workspace.open(parent.id)}>
          {parent.title}
        </button>
      )}
      <SavedInput
        key={item.id}
        className="title"
        aria-label="Title"
        value={item.title}
        placeholder={title}
        required={!untitled}
        wraps
        readOnly={!canWrite}
        onSave={(title) => store.rename(item.id, title.trim() && title)}
        onDone={renamed}
        onEnter={() => workspace.editor?.view.focus()}
      />
    </header>
  );
}

export function Chips({
  values,
  label,
  canWrite,
  onAdd,
  onRemove,
}: {
  values: string[];
  label: string;
  canWrite: boolean;
  onAdd: (value: string) => void;
  onRemove: (value: string) => void;
}) {
  const [draft, setDraft] = useState("");
  const add = () => {
    const value = draft.trim();
    setDraft("");
    if (value && !values.includes(value)) onAdd(value);
  };
  return (
    <span className="chips">
      {values.map((value) => (
        <span key={value} className="chip">
          {value}
          {canWrite && (
            <button
              type="button"
              aria-label={`Remove ${label} ${value}`}
              onClick={() => onRemove(value)}
            >
              <Icon name="close" />
            </button>
          )}
        </span>
      ))}
      {canWrite && (
        <input
          value={draft}
          placeholder={`Add ${label}`}
          aria-label={`Add ${label}`}
          onChange={(event) => setDraft(event.target.value)}
          onBlur={add}
          onKeyDown={(event) => {
            if (event.key === "Enter" || event.key === ",") {
              event.preventDefault();
              add();
            }
          }}
        />
      )}
    </span>
  );
}

function Body({ node, canWrite }: { node: OutlineNode; canWrite: boolean }) {
  const { id } = node;
  const workspace = useWorkspace();
  const store = useProjectStore();
  const matcher = useSnapshot((snapshot) => snapshot.matcher);
  const spellcheck = useSnapshot((snapshot) => snapshot.spellcheck);
  const title = useSnapshot((snapshot) => displayTitle(snapshot.outline, node));
  const shownTitle = useRef(title);
  shownTitle.current = title;
  const stored = useSnapshot(() => store.project.node(id)?.body !== undefined);
  const resolved = useSnapshot(() =>
    store.project
      .comments()
      .filter((comment) => comment.resolved && comment.node === id)
      .map((comment) => `[data-comment="${CSS.escape(comment.id)}"]`)
      .join(),
  );
  const mount = useRef<HTMLDivElement>(null);
  const editor = useRef<Editor>(undefined);
  const missing = !canWrite && !stored;

  useEffect(() => {
    if (missing || !mount.current) return;
    const source = canWrite
      ? store.editorHistory(id)
      : { body: store.project.node(id)?.body, history: undefined };
    if (!source?.body) return;
    const { project, room } = store;
    const scroller = mount.current.closest<HTMLElement>(".page-scroll")!;

    const created = createEditor(mount.current, {
      doc: project.doc,
      body: source.body,
      history: source.history,
      node: id,
      matcher: store.snapshot.matcher,
      label: () => `Text of ${shownTitle.current}`,
      spellcheck,
      actions: {
        pickLink: (range) => workspace.set({ dialog: { type: "link", range } }),
        comment: () => startComment(workspace, id),
        editComment: () => {
          const { $from } = created.view.state.selection;
          const mark = $from.marks().find((one) => one.type === schema.marks.comment);
          if (!mark) return startComment(workspace, id);
          workspace.showPanel("comments");
          workspace.set({ comment: { id: mark.attrs.value, editing: true } });
        },
      },
      onUpdate: (_, { typed, moved }) => {
        workspace.editorChanged();
        if (prefs.get().typewriter && (typed || moved)) centreCaret(created, scroller);
      },
      onComposing: (composing) => (composing ? room.hold() : room.release()),
      onOpenEntity: (entities) => {
        const { nodes } = workspace.store.snapshot.outline;
        const [first, ...others] = entities.filter((entity) => nodes.has(entity));
        if (others.length) workspace.set({ dialog: { type: "which", entities } });
        else if (first) workspace.open(first);
      },
      onOpenComment: (comment) => {
        workspace.showPanel("comments");
        workspace.set({ comment: { id: comment, editing: false } });
      },
    });
    editor.current = created;

    const jump = workspace.takeJump(id);
    const place = workspace.places.get(id);
    if (jump) created.select(jump.from, jump.to);
    else if (place) {
      created.select(place.from, place.to);
      scroller.scrollTop = place.scroll;
    }
    if (canWrite && (jump || !document.activeElement?.matches("input, textarea")))
      created.view.focus();
    workspace.attachEditor(created);
    return () => {
      workspace.places.set(id, { ...created.selection(), scroll: scroller.scrollTop });
      workspace.attachEditor(undefined);
      editor.current = undefined;
      created.destroy();
    };
  }, [store, workspace, id, canWrite, missing, spellcheck]);

  useEffect(() => {
    if (editor.current) setMatcher(editor.current.view, matcher);
  }, [matcher, title]);

  if (missing) return <p className="quiet">Nothing written yet.</p>;
  return (
    <>
      {resolved && (
        <style>{`.prose :is(${resolved}) { background: none; border-bottom: 0; }`}</style>
      )}
      <div ref={mount} />
      <NameCard />
    </>
  );
}

function startComment(workspace: Workspace, node: NodeId) {
  const view = workspace.editor?.view;
  if (!view) return;
  if (!markableRange(view.state)) return workspace.notify("Select the words to comment on.");
  const id = workspace.store.project.addComment(node, "");
  addCommentMark(id)(view.state, view.dispatch);
  workspace.showPanel("comments");
  workspace.set({ comment: { id, editing: true } });
}

function centreCaret({ view }: Editor, scroller: HTMLElement) {
  const caret = view.coordsAtPos(view.state.selection.head);
  const box = scroller.getBoundingClientRect();
  scroller.scrollTop += caret.top - (box.top + box.height * 0.45);
}

function Contents({ node }: { node: OutlineNode }) {
  const workspace = useWorkspace();
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const words = useSnapshot((snapshot) => snapshot.words);
  const canWrite = useCanWrite();
  if (!node.children.length) {
    const start =
      node.kind === "chapter"
        ? { label: "Start writing", run: () => workspace.addScene(node.id) }
        : node.kind === "act"
          ? { label: "Add a chapter", run: () => createItem(workspace, "manuscript", "chapter") }
          : undefined;
    return (
      <div className="empty">
        <p>Nothing in here yet.</p>
        {canWrite && !node.trashed && start && (
          <button type="button" className="button primary" onClick={start.run}>
            {start.label}
          </button>
        )}
      </div>
    );
  }
  return (
    <ul className="contents">
      {node.children.map((id) => {
        const child = outline.nodes.get(id);
        if (!child) return null;
        return (
          <li key={id}>
            <button type="button" onClick={() => workspace.open(id)}>
              <span>{displayTitle(outline, child)}</span>
              <small>{plural(totalWords(outline, words, id), "word")}</small>
              <Opening id={openedBy(outline, id)} />
            </button>
          </li>
        );
      })}
    </ul>
  );
}

const OPENING_LENGTH = 180;

function Opening({ id }: { id: NodeId }) {
  const { project } = useProjectStore();
  useSnapshot((snapshot) => snapshot.words.get(id));
  const text = project.node(id)?.text.slice(0, OPENING_LENGTH).replace(/\s+/g, " ").trim();
  return text ? <q>{text}</q> : null;
}

const BLOCK_LABELS: Record<Block, string> = {
  p: "Paragraph",
  h1: "Heading 1",
  h2: "Heading 2",
  h3: "Heading 3",
  quote: "Quote",
  break: "Scene break",
};
const FORMAT_KEYS: Record<Format, { label: string; keys: string; sample: string }> = {
  bold: { label: "Bold", keys: "Mod+B", sample: "B" },
  italic: { label: "Italic", keys: "Mod+I", sample: "I" },
  underline: { label: "Underline", keys: "Mod+U", sample: "U" },
};

function Toolbar({ node }: { node: NodeId }) {
  const workspace = useWorkspace();
  useWorkspaceState((state) => state.editorTick);
  const view = workspace.editor?.view;
  const run = (command: Command) => {
    if (!view) return;
    command(view.state, view.dispatch, view);
    view.focus();
  };
  const marks = view ? activeMarks(view.state) : [];
  const blocks = view
    ? new Set(selectedParagraphs(view.state).map(({ node }) => node.attrs.block as Block))
    : new Set<Block>();
  const block = blocks.size === 1 ? [...blocks][0]! : "";
  return (
    <div
      className="toolbar"
      role="toolbar"
      aria-label="Formatting"
      onMouseDown={(event) => event.preventDefault()}
    >
      <Menu
        label="Paragraph style"
        className="pick block-pick"
        items={BLOCKS.filter((one) => one !== "break").map((one) => ({
          label: BLOCK_LABELS[one],
          checked: one === block,
          run: () => run(setBlock(one)),
        }))}
      >
        {block ? BLOCK_LABELS[block] : "Mixed"}
        <Icon name="down" />
      </Menu>
      <span className="divider" />
      {(Object.keys(FORMATS) as Format[]).map((format) => {
        const { label, keys, sample } = FORMAT_KEYS[format];
        return (
          <button
            key={format}
            type="button"
            className={`icon-button sample ${format}`}
            aria-label={label}
            title={withKeys(label, keys)}
            aria-pressed={marks.some((mark) => mark.type.name === format)}
            onClick={() => run(toggleFormat(format))}
          >
            {sample}
          </button>
        );
      })}
      <IconButton
        icon="highlight"
        label={withKeys("Highlight", "Mod+Shift+H")}
        pressed={!!view && isHighlighted(view.state)}
        onClick={() => run(toggleHighlight)}
      />
      <span className="divider" />
      <IconButton
        icon="link"
        label={withKeys("Link a character or place", "Mod+K")}
        onClick={() => workspace.set({ dialog: { type: "link" } })}
      />
      <IconButton
        icon="comment"
        label={withKeys("Comment", "Mod+Shift+M")}
        onClick={() => startComment(workspace, node)}
      />
      <IconButton
        icon="break"
        label={withKeys("Scene break", "Mod+Shift+Enter")}
        onClick={() => run(insertSceneBreak)}
      />
      <IconButton
        icon="clear"
        label={withKeys("Clear formatting", "Mod+\\")}
        onClick={() => run(clearFormatting)}
      />
    </div>
  );
}

function FindBar({ canWrite }: { canWrite: boolean }) {
  const workspace = useWorkspace();
  const mode = useWorkspaceState((state) => state.find);
  useWorkspaceState((state) => state.editorTick);
  const [text, setText] = useState("");
  const [replacement, setReplacement] = useState("");
  const [matchCase, setMatchCase] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const view = workspace.editor?.view;
  const replacing = canWrite && mode === "replace";

  useEffect(() => {
    if (mode === "closed") return;
    input.current?.focus();
    input.current?.select();
  }, [mode]);
  useEffect(() => {
    // On moving to another text, the first render still sees the editor that is on its way out.
    if (view && !view.isDestroyed)
      setQuery(
        view,
        mode === "closed" || !text ? undefined : { text, matchCase, wholeWords: replacing },
      );
  }, [view, mode, text, matchCase, replacing]);

  if (mode === "closed" || !view) return null;
  const { matches, current, replaced } = searchState(view);
  const found = !matches.length
    ? "No matches"
    : current < 0
      ? plural(matches.length, "match", "matches")
      : `${current + 1} of ${matches.length}`;
  const close = () => {
    workspace.set({ find: "closed" });
    view.focus();
  };
  return (
    <search
      className="find"
      onKeyDown={(event) => {
        if (event.key === "Escape") close();
      }}
    >
      <input
        ref={input}
        autoFocus
        value={text}
        placeholder="Find"
        aria-label="Find"
        onChange={(event) => setText(event.target.value.normalize("NFC"))}
        onKeyDown={(event) => {
          if (event.key === "Enter") stepMatch(view, event.shiftKey ? -1 : 1);
        }}
      />
      <output>{replaced ? `Replaced ${replaced}` : text && found}</output>
      <IconButton
        icon="up"
        label={withKeys("Previous match", "Mod+Shift+G")}
        onClick={() => stepMatch(view, -1)}
      />
      <IconButton
        icon="down"
        label={withKeys("Next match", "Mod+G")}
        onClick={() => stepMatch(view, 1)}
      />
      <button
        type="button"
        className="icon-button"
        title="Match case"
        aria-pressed={matchCase}
        onClick={() => setMatchCase(!matchCase)}
      >
        Aa
      </button>
      {replacing && (
        <>
          <input
            value={replacement}
            placeholder="Replace whole words"
            aria-label="Replace with"
            onChange={(event) => setReplacement(event.target.value.normalize("NFC"))}
            onKeyDown={(event) => {
              if (event.key === "Enter") replaceMatch(view, replacement);
            }}
          />
          <button
            type="button"
            className="button"
            disabled={!matches.length}
            onClick={() => replaceMatch(view, replacement)}
          >
            Replace
          </button>
          <button
            type="button"
            className="button"
            disabled={!matches.length}
            onClick={() => replaceAllMatches(view, replacement)}
          >
            Replace all
          </button>
        </>
      )}
      <IconButton icon="close" label="Close" onClick={close} />
    </search>
  );
}

export function SelectionWords() {
  const workspace = useWorkspace();
  useWorkspaceState((state) => state.editorTick);
  const state = workspace.editor?.view.state;
  if (!state || state.selection.empty) return null;
  const { from, to } = state.selection;
  return <span>{plural(countWords(state.doc.textBetween(from, to, "\n")), "word")} selected</span>;
}

/** Keeps the open tab in view, and says when the others don't all fit. */
function useCrowded(view: string, titles: string) {
  const list = useRef<HTMLDivElement>(null);
  const [crowded, setCrowded] = useState(false);
  useLayoutEffect(() => {
    const { current } = list;
    if (!current) return;
    const fit = () => {
      setCrowded(current.scrollWidth > current.clientWidth);
      current.querySelector("[data-current]")?.scrollIntoView({ inline: "nearest" });
    };
    fit();
    const watch = new ResizeObserver(fit);
    watch.observe(current);
    return () => watch.disconnect();
  }, [view, titles]);
  return { list, crowded };
}

export function Tabs() {
  const workspace = useWorkspace();
  const { tabs, view } = useWorkspaceState((state) => state);
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const { sidebar, ...stored } = usePrefs();
  const panel = stored[workspace.panelPref];
  const open = isPage(view) ? undefined : outline.nodes.get(view);
  const shown = tabs.filter((id) => id === view || outline.nodes.has(id));
  const titleOf = (id: NodeId, title = displayTitle) => {
    const node = outline.nodes.get(id);
    return node ? title(outline, node) : "Missing";
  };
  const { list, crowded } = useCrowded(view, shown.map((id) => titleOf(id)).join("\n"));
  return (
    <div className="tabs">
      <IconButton
        icon="sidebar"
        label="Show or hide the sidebar"
        pressed={sidebar}
        onClick={() => prefs.set({ sidebar: !sidebar })}
      />
      <div className="tab-list" role="tablist" ref={list}>
        {shown.map((id) => {
          const title = titleOf(id);
          return (
            <span key={id} className="tab" data-current={id === view || undefined}>
              <button
                type="button"
                role="tab"
                aria-selected={id === view}
                title={titleOf(id, fullTitle)}
                onClick={() => workspace.open(id)}
                onAuxClick={() => workspace.closeTab(id)}
              >
                {title}
              </button>
              <button
                type="button"
                aria-label={`Close ${title}`}
                onClick={() => workspace.closeTab(id)}
              >
                <Icon name="close" />
              </button>
            </span>
          );
        })}
      </div>
      {crowded && (
        <Menu
          label="All open tabs"
          items={shown.map((id) => ({
            label: titleOf(id, fullTitle),
            checked: id === view,
            run: () => workspace.open(id),
          }))}
        >
          <Icon name="down" />
        </Menu>
      )}
      {open && hasBody(open.kind) && (
        <button
          type="button"
          className="pick"
          title={withKeys("Focus mode", "Mod+Shift+D")}
          onClick={() => {
            workspace.set({ focus: true });
            workspace.editor?.view.focus();
          }}
        >
          <Icon name="focus" />
          <span>Focus</span>
        </button>
      )}
      {!isPage(view) && (
        <IconButton
          icon="panel"
          label="Show or hide the side panel"
          pressed={panel}
          onClick={() => prefs.set({ [workspace.panelPref]: !panel })}
        />
      )}
    </div>
  );
}
