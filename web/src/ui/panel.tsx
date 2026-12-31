import { useEffect, useMemo, useRef, useState } from "react";
import { keys } from "../app/keys";
import { appearances, entitiesIn, placeOf } from "../app/mentions";
import { displayTitle, fullTitle, liveNodes } from "../app/outline";
import type { Panel } from "../app/workspace";
import { isPage } from "../app/workspace";
import type { Attachment, Comment, Version } from "../doc/project";
import { hasBody, type NodeId, templateById, TEMPLATES } from "../doc/schema";
import { snippet, wordDiff } from "../doc/words";
import { removeCommentMarks } from "../editor/commands";
import { Chips } from "./editor-pane";
import {
  useCanWrite,
  useProjectStore,
  useSnapshot,
  useWorkspace,
  useWorkspaceState,
} from "./hooks";
import { dateTime, IconButton, Modal, plural, SavedInput } from "./kit";
import { usePicture } from "./picture";

const PANELS: Record<Panel, string> = {
  sheet: "Sheet",
  comments: "Comments",
  versions: "Versions",
};

export function SidePanel() {
  const workspace = useWorkspace();
  const { view, panel } = useWorkspaceState((state) => state);
  const node = useSnapshot((snapshot) => snapshot.outline.nodes.get(view as NodeId));
  const open = node && !isPage(view) ? node : undefined;
  return (
    <aside className="panel" aria-label="Side panel">
      <div className="panel-tabs" role="tablist">
        {(Object.keys(PANELS) as Panel[]).map((one) => (
          <button
            key={one}
            type="button"
            role="tab"
            aria-selected={panel === one}
            onClick={() => workspace.set({ panel: one })}
          >
            {PANELS[one]}
          </button>
        ))}
      </div>
      <div className="panel-body" role="tabpanel" aria-label={PANELS[panel]}>
        {panel === "sheet" ? (
          <SheetPanel open={open?.id} />
        ) : !open ? (
          <p className="quiet">Open something to see its {PANELS[panel].toLowerCase()}.</p>
        ) : panel === "comments" ? (
          <Comments key={open.id} id={open.id} />
        ) : (
          <Versions key={open.id} id={open.id} />
        )}
      </div>
    </aside>
  );
}

function useNode(id: NodeId | undefined) {
  const store = useProjectStore();
  useSnapshot((snapshot) => snapshot.revision);
  return id && store.project.node(id);
}

/** What is kept in view, or else what is open. */
function SheetPanel({ open }: { open: NodeId | undefined }) {
  const workspace = useWorkspace();
  const { reference, ownSheet } = useWorkspaceState((state) => state);
  const kept = useNode(ownSheet ? undefined : reference);
  if (kept && kept.id !== open) return <Kept key={kept.id} id={kept.id} />;
  return (
    <>
      {open && <Sheet key={open} id={open} />}
      <button
        type="button"
        className="button"
        onClick={() => workspace.set({ dialog: { type: "reference" } })}
      >
        Choose something to keep in view
      </button>
    </>
  );
}

function Kept({ id }: { id: NodeId }) {
  const workspace = useWorkspace();
  const node = useNode(id);
  const words = useSnapshot((snapshot) => snapshot.words.get(id) ?? 0);
  const title = useSnapshot(({ outline }) => {
    const shown = outline.nodes.get(id);
    return shown && fullTitle(outline, shown);
  });
  if (!node) return null;
  return (
    <>
      <div className="inline">
        <h2 className="gap">{title}</h2>
        <IconButton
          icon="close"
          label="Close"
          onClick={() => workspace.set({ reference: undefined })}
        />
      </div>
      <div className="inline">
        <button type="button" className="button" onClick={() => workspace.open(id)}>
          Open
        </button>
        <button
          type="button"
          className="button"
          onClick={() => workspace.set({ dialog: { type: "reference" } })}
        >
          Change
        </button>
      </div>
      {node.kind === "entity" && <Sheet id={id} />}
      {words > 0 && <ReferenceText id={id} />}
      {hasBody(node.kind) && node.kind !== "entity" && (
        <p className="quiet">{plural(words, "word")}</p>
      )}
    </>
  );
}

function Sheet({ id }: { id: NodeId }) {
  const { project } = useProjectStore();
  const trashed = useSnapshot((snapshot) => snapshot.outline.nodes.get(id)?.trashed);
  const canWrite = useCanWrite() && !trashed;
  const node = useNode(id);
  if (!node) return null;
  if (node.kind !== "entity")
    return (
      <>
        {hasBody(node.kind) && <Cast id={id} />}
        <Attachments id={id} canWrite={canWrite} />
      </>
    );
  const template = templateById(node.template);
  const { fields } = node;
  const known = new Set(template.fields.map((field) => field.key));
  const extra = Object.keys(fields)
    .filter((key) => !known.has(key) && fields[key])
    .map((key) => ({ key, label: key.replaceAll("_", " "), multiline: true }));
  return (
    <>
      <label className="field">
        <span>Type</span>
        <select
          value={template.id}
          disabled={!canWrite}
          onChange={(event) => project.edit(id, (one) => one.set("template", event.target.value))}
        >
          {TEMPLATES.map((one) => (
            <option key={one.id} value={one.id}>
              {one.label}
            </option>
          ))}
        </select>
      </label>
      <div className="field">
        <span>Also called</span>
        <Chips
          values={node.aliases}
          label="name"
          canWrite={canWrite}
          onAdd={(alias) => project.edit(id, (one) => one.addTo("aliases", alias))}
          onRemove={(alias) => project.edit(id, (one) => one.removeFrom("aliases", alias))}
        />
      </div>
      {[...template.fields, ...extra].map(({ key, label, multiline }) => (
        <label key={key} className="field">
          <span>{label}</span>
          <SavedInput
            multiline={multiline}
            value={fields[key] ?? ""}
            readOnly={!canWrite}
            onSave={(value) => project.edit(id, (one) => one.setField(key, value))}
          />
        </label>
      ))}
      <Relations id={id} canWrite={canWrite} />
      <Appearances id={id} />
      <Attachments id={id} canWrite={canWrite} />
    </>
  );
}

function Cast({ id }: { id: NodeId }) {
  const store = useProjectStore();
  const workspace = useWorkspace();
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const matcher = useSnapshot((snapshot) => snapshot.matcher);
  const words = useSnapshot((snapshot) => snapshot.words);
  const found = useMemo(() => {
    const node = store.project.node(id);
    return node ? entitiesIn(node, matcher) : [];
    // `words` changes whenever text does.
  }, [store, id, matcher, words]);
  return (
    <section>
      <h3>In this text</h3>
      {found.length === 0 && (
        <p className="quiet">Names from your world appear here when you mention them.</p>
      )}
      <ul className="links">
        {found.map(([entity, mentions]) => (
          <li key={entity}>
            <button type="button" onClick={() => workspace.keepInView(entity)}>
              {outline.nodes.get(entity)?.title ?? "Deleted"}
              <small>{mentions.length}</small>
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}

function Appearances({ id }: { id: NodeId }) {
  const store = useProjectStore();
  const workspace = useWorkspace();
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const words = useSnapshot((snapshot) => snapshot.words);
  const found = useMemo(() => appearances(store, outline, id), [store, outline, words, id]);
  const canWrite = useCanWrite();
  const scenes = found.filter(({ node }) => node.space === "manuscript").length;
  return (
    <section>
      <h3>Appears in</h3>
      {found.length === 0 && (
        <p className="quiet">
          Not mentioned anywhere yet.
          {canWrite && ` Type this name in a chapter, or link it with ${keys("Mod+K")}.`}
        </p>
      )}
      {scenes > 0 && (
        <button
          type="button"
          className="button"
          title="List only the scenes that mention this name"
          onClick={() => workspace.showMentions(id)}
        >
          Show {plural(scenes, "scene")} in Manuscript
        </button>
      )}
      <ul className="links">
        {found.map(({ node, text, mentions }) => {
          const { from, to } = mentions[0]!;
          const title = [placeOf(outline, node), displayTitle(outline, node)];
          return (
            <li key={node.id}>
              <button type="button" onClick={() => workspace.open(node.id, { from, to })}>
                {title.filter(Boolean).join(", ")}
                <small>{mentions.length}</small>
                <q>{snippet(text, from, to)}</q>
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function Relations({ id, canWrite }: { id: NodeId; canWrite: boolean }) {
  const { project } = useProjectStore();
  const workspace = useWorkspace();
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const node = useNode(id);
  const [kind, setKind] = useState("");
  const others = [...liveNodes(outline)].filter((one) => one.kind === "entity" && one.id !== id);
  return (
    <section>
      <h3>Relations</h3>
      <ul className="links">
        {node?.relations.map((relation, index) => (
          <li key={index}>
            <button type="button" onClick={() => workspace.open(relation.to)}>
              <em>{relation.kind || "related to"}</em>{" "}
              {outline.nodes.get(relation.to)?.title ?? "Deleted"}
              {relation.note && <q>{relation.note}</q>}
            </button>
            {canWrite && (
              <IconButton
                icon="close"
                label="Remove relation"
                onClick={() => project.edit(id, (one) => one.removeAt("relations", index))}
              />
            )}
          </li>
        ))}
      </ul>
      {canWrite && others.length > 0 && (
        <div className="inline">
          <input
            value={kind}
            placeholder="sister of, rival of…"
            aria-label="How they are related"
            onChange={(event) => setKind(event.target.value)}
          />
          <select
            aria-label="Related to"
            value=""
            onChange={(event) => {
              const to = event.target.value as NodeId;
              project.edit(id, (one) =>
                one.addRecord("relations", { to, kind: kind.trim(), note: "" }),
              );
              setKind("");
            }}
          >
            <option value="" disabled>
              Choose…
            </option>
            {others.map((one) => (
              <option key={one.id} value={one.id}>
                {one.title}
              </option>
            ))}
          </select>
        </div>
      )}
    </section>
  );
}

function Attachments({ id, canWrite }: { id: NodeId; canWrite: boolean }) {
  const store = useProjectStore();
  const workspace = useWorkspace();
  const node = useNode(id);
  const [busy, setBusy] = useState(false);
  const attachments = node?.attachments ?? [];
  if (!attachments.length && !canWrite) return null;
  return (
    <section>
      <h3>Attachments</h3>
      <ul className="attachments">
        {attachments.map((attachment, index) => (
          <li key={attachment.path + index}>
            <AttachmentView attachment={attachment} />
            {canWrite && (
              <IconButton
                icon="close"
                label={`Remove ${attachment.name}`}
                onClick={() => store.project.edit(id, (one) => one.removeAt("attachments", index))}
              />
            )}
          </li>
        ))}
      </ul>
      {canWrite && (
        <label className="button file">
          {busy ? "Uploading…" : "Add files…"}
          <input
            type="file"
            multiple
            disabled={busy}
            onChange={async ({ target }) => {
              setBusy(true);
              await workspace.attempt(async () => {
                for (const file of target.files ?? []) await store.attach(id, file);
              });
              setBusy(false);
              target.value = "";
            }}
          />
        </label>
      )}
    </section>
  );
}

function AttachmentView({ attachment }: { attachment: Attachment }) {
  const { name, path } = attachment;
  const store = useProjectStore();
  const workspace = useWorkspace();
  const available = useSnapshot((snapshot) => snapshot.room.assets.has(path));
  const picture = usePicture(attachment);

  const save = () =>
    workspace.attempt(async () => {
      // Never the stored type: a page served from this origin could act as the signed-in person.
      const href = URL.createObjectURL(await store.download(path, "application/octet-stream"));
      const link = document.createElement("a");
      link.href = href;
      link.download = name;
      link.click();
      setTimeout(() => URL.revokeObjectURL(href), 10_000);
    });
  return (
    <button type="button" disabled={!available} onClick={save} title={`Download ${name}`}>
      {picture.state === "ready" && <img src={picture.url} alt="" />}
      {name}
      {!available && <small>Not available yet</small>}
    </button>
  );
}

interface Quote {
  from: number;
  to: number;
  text: string;
}

function commentedText(store: ReturnType<typeof useProjectStore>, id: NodeId): Map<string, Quote> {
  const quotes = new Map<string, Quote>();
  let at = 0;
  for (const part of store.project.node(id)?.body?.toDelta() ?? []) {
    const text = part.insert ?? "";
    const comment = part.attributes?.comment as string | undefined;
    const quote = comment && quotes.get(comment);
    if (quote) {
      quote.to = at + text.length;
      quote.text += text;
    } else if (comment) quotes.set(comment, { from: at, to: at + text.length, text });
    at += text.length;
  }
  return quotes;
}

function Comments({ id }: { id: NodeId }) {
  const store = useProjectStore();
  const all = useSnapshot((snapshot) => snapshot.comments);
  const words = useSnapshot((snapshot) => snapshot.words);
  const workspace = useWorkspace();
  const showResolved = useWorkspaceState((state) => state.resolvedShown);
  const comments = all.filter((comment) => comment.node === id);
  const resolved = comments.filter((comment) => comment.resolved).length;
  const quotes = useMemo(() => commentedText(store, id), [store, id, words, all]);
  const shown = comments
    .filter((comment) => showResolved || !comment.resolved)
    .sort((a, b) => (quotes.get(a.id)?.from ?? Infinity) - (quotes.get(b.id)?.from ?? Infinity));
  return (
    <>
      {shown.length === 0 && (
        <p className="quiet">
          Select some words and press {keys("Mod+Shift+M")} to comment on them.
        </p>
      )}
      <ul className="comments">
        {shown.map((comment) => (
          <CommentCard
            key={comment.id}
            comment={comment}
            node={id}
            quote={quotes.get(comment.id)}
          />
        ))}
      </ul>
      {resolved > 0 && (
        <button
          type="button"
          className="button"
          onClick={() => workspace.set({ resolvedShown: !showResolved })}
        >
          {showResolved ? "Hide" : "Show"} {resolved} resolved
        </button>
      )}
    </>
  );
}

function CommentCard({
  comment,
  node,
  quote,
}: {
  comment: Comment;
  node: NodeId;
  quote: Quote | undefined;
}) {
  const workspace = useWorkspace();
  const { project } = useProjectStore();
  const canWrite = useCanWrite();
  const active = useWorkspaceState((state) =>
    state.comment?.id === comment.id ? state.comment : undefined,
  );
  const card = useRef<HTMLLIElement>(null);
  useEffect(() => {
    if (!active) return;
    card.current?.scrollIntoView({ block: "nearest" });
    if (active.editing) card.current?.querySelector("textarea")?.focus();
  }, [active]);
  const remove = () => {
    const view = workspace.editor?.view;
    if (view) view.dispatch(removeCommentMarks(view.state, comment.id));
    project.removeComment(comment.id);
  };
  return (
    <li
      ref={card}
      data-current={active ? true : undefined}
      data-resolved={comment.resolved || undefined}
    >
      <button
        type="button"
        className="quote"
        disabled={!quote}
        onClick={() => quote && workspace.open(node, quote)}
      >
        {quote ? quote.text : "The words this was about are gone."}
      </button>
      <SavedInput
        multiline
        value={comment.text}
        placeholder="Write a comment"
        aria-label="Comment"
        readOnly={!canWrite}
        onSave={(text) => project.setCommentText(comment.id, text)}
      />
      <footer>
        <time>{dateTime(comment.created)}</time>
        {canWrite && (
          <>
            <button
              type="button"
              onClick={() => project.resolveComment(comment.id, !comment.resolved)}
            >
              {comment.resolved ? "Reopen" : "Resolve"}
            </button>
            <button type="button" onClick={remove}>
              Delete
            </button>
          </>
        )}
      </footer>
    </li>
  );
}

const versionTime = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
  hour: "2-digit",
  minute: "2-digit",
});

function Versions({ id }: { id: NodeId }) {
  const store = useProjectStore();
  const workspace = useWorkspace();
  const canWrite = useCanWrite();
  const node = useNode(id);
  const [typed, setTyped] = useState<string>();
  const label = typed ?? `Version ${versionTime.format()}`;
  const [comparing, setComparing] = useState<Version>();
  const [deleting, setDeleting] = useState<Version>();
  if (!node || !hasBody(node.kind)) return <p className="quiet">Only texts have versions.</p>;
  const versions = store.project.versions(id);
  return (
    <>
      {canWrite && (
        <form
          className="inline"
          onSubmit={(event) => {
            event.preventDefault();
            if (!node.body) return workspace.notify("There is nothing to save yet.");
            store.project.saveVersion(id, label.trim() || "Version");
            setTyped(undefined);
          }}
        >
          <input
            value={label}
            aria-label="Version name"
            onChange={(event) => setTyped(event.target.value)}
          />
          <button type="submit" className="button">
            Save version
          </button>
        </form>
      )}
      {versions.length === 0 && (
        <p className="quiet">Save a version before a big change so you can go back to it.</p>
      )}
      <ul className="versions">
        {versions.map((version) => (
          <li key={version.id}>
            <strong>{version.label}</strong>
            <time>{dateTime(version.created)}</time>
            <footer>
              <button
                type="button"
                onClick={() =>
                  workspace.attempt(() => {
                    store.project.versionBody(version);
                    setComparing(version);
                  })
                }
              >
                Compare
              </button>
              {canWrite && (
                <>
                  <button
                    type="button"
                    onClick={() =>
                      workspace.attempt(() => {
                        store.restoreVersion(version);
                        workspace.notify("Restored. The text it replaced is saved as a version.");
                      })
                    }
                  >
                    Restore
                  </button>
                  <button type="button" onClick={() => setDeleting(version)}>
                    Delete
                  </button>
                </>
              )}
            </footer>
          </li>
        ))}
      </ul>
      {comparing && (
        <Modal title={`Since “${comparing.label}”`} onClose={() => setComparing(undefined)}>
          <Difference version={comparing} />
        </Modal>
      )}
      {deleting && (
        <Modal
          title={`Delete the version “${deleting.label}”?`}
          onClose={() => setDeleting(undefined)}
        >
          <p>Your current text stays as it is. You can’t undo this.</p>
          <footer>
            <button
              type="button"
              className="button"
              autoFocus
              onClick={() => setDeleting(undefined)}
            >
              Keep it
            </button>
            <button
              type="button"
              className="button danger"
              onClick={() => {
                store.project.removeVersion(deleting.id);
                setDeleting(undefined);
              }}
            >
              Delete version
            </button>
          </footer>
        </Modal>
      )}
    </>
  );
}

function Difference({ version }: { version: Version }) {
  const { project } = useProjectStore();
  const spans = useMemo(
    () => wordDiff(project.versionBody(version).text, project.node(version.node)?.text ?? ""),
    [project, version],
  );
  const changed = spans.some((span) => span.kind);
  return (
    <div className="diff">
      {!changed && <p className="quiet">Nothing has changed since this version.</p>}
      {spans.map((span, index) => {
        const Tag = span.kind ?? "span";
        return <Tag key={index}>{span.text}</Tag>;
      })}
    </div>
  );
}

function ReferenceText({ id }: { id: NodeId }) {
  const store = useProjectStore();
  useSnapshot((snapshot) => snapshot.words);
  return (
    <div className="reference-text">
      {(store.project.node(id)?.text ?? "").split("\n").map((line, index) => (
        <p key={index}>{line}</p>
      ))}
    </div>
  );
}
