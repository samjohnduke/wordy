import { store as remember } from "./prefs";
import type { LoroDoc, LoroEventBatch } from "loro-crdt";
import { Matcher } from "../doc/mentions";
import { type Comment, Project, type Version } from "../doc/project";
import type { NodeId } from "../doc/schema";
import { countWords } from "../doc/words";
import { Histories } from "../editor/history";
import { getAsset, putAsset } from "../sync/api";
import { Room, type RoomState } from "../sync/room";
import type { ProjectMeta, Storage } from "../sync/storage";
import { EMPTY_OUTLINE, type Outline, type OutlineNode, readOutline } from "./outline";
import { usesOf } from "./rename";

const COUNT_AFTER_MS = 300;
const COUNT_SLICE_MS = 12;

export interface Snapshot {
  /** False until this copy holds a project, stored here or received from the room. */
  ready: boolean;
  name: string;
  outline: Outline;
  matcher: Matcher;
  words: ReadonlyMap<NodeId, number>;
  /** Undefined until every scene has been counted once. */
  manuscriptWords: number | undefined;
  comments: Comment[];
  spellcheck: boolean;
  /** Changes with everything except body text. */
  revision: number;
  room: RoomState;
}

const sameNames = (a: OutlineNode, b: OutlineNode | undefined) =>
  a.title === b?.title && a.aliases.join("\n") === b.aliases.join("\n") && a.trashed === b.trashed;

export const wordsKey = (id: string) => `wordy-words-${id}`;

export class ProjectStore {
  readonly project: Project;
  readonly room: Room;
  readonly histories: Histories;
  snapshot: Snapshot;

  private readonly listeners = new Set<() => void>();
  private readonly uncounted = new Set<NodeId>();
  private countTimer: ReturnType<typeof setTimeout> | undefined;
  private refreshing = false;
  private readonly stop: (() => void)[] = [];

  constructor(
    readonly id: string,
    doc: LoroDoc,
    storage: Storage | undefined,
    meta: ProjectMeta | undefined,
    waiting: Uint8Array[] = [],
  ) {
    this.project = new Project(doc);
    this.histories = new Histories(doc);
    this.room = new Room(
      id,
      doc,
      storage,
      meta,
      waiting,
      () => (this.project.root("manuscript") ? this.project.name : ""),
      (room) => this.roomChanged(room),
    );
    this.snapshot = {
      ready: false,
      name: "",
      outline: EMPTY_OUTLINE,
      matcher: new Matcher([]),
      words: new Map(),
      manuscriptWords: undefined,
      comments: [],
      spellcheck: true,
      revision: 0,
      room: this.room.state,
    };
    this.refresh();
  }

  start() {
    this.stop.push(this.project.doc.subscribe((batch) => this.changed(batch)));
    const visible = () => {
      if (document.visibilityState === "visible") this.room.reconnectNow();
    };
    const leaving = (event: BeforeUnloadEvent) => {
      if (this.room.atRisk) event.preventDefault();
    };
    window.addEventListener("online", this.room.reconnectNow);
    window.addEventListener("beforeunload", leaving);
    document.addEventListener("visibilitychange", visible);
    this.stop.push(() => {
      window.removeEventListener("online", this.room.reconnectNow);
      window.removeEventListener("beforeunload", leaving);
      document.removeEventListener("visibilitychange", visible);
    });
    this.room.connect();
  }

  close() {
    clearTimeout(this.countTimer);
    for (const stop of this.stop) stop();
    this.room.close();
    this.listeners.clear();
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };
  private update(change: Partial<Snapshot>) {
    const { manuscriptWords } = change;
    if (manuscriptWords !== undefined && manuscriptWords !== this.snapshot.manuscriptWords)
      remember(wordsKey(this.id), manuscriptWords);
    this.snapshot = { ...this.snapshot, ...change };
    for (const listener of [...this.listeners]) listener();
  }

  private roomChanged(room: RoomState) {
    const arrived = room.status === "live" && this.snapshot.room.status !== "live";
    this.update({ room });
    // Only once the room has sent everything, or two devices would each create the folders.
    if (arrived && !room.stuck && room.role !== "reader" && this.project.root("manuscript"))
      this.project.ensureRoots();
  }

  private changed(batch: LoroEventBatch) {
    let other = false;
    for (const { path } of batch.events) {
      if (path[0] === "nodes" && path[2] === "body") this.recount(path[1] as NodeId);
      else other = true;
    }
    if (!other || this.refreshing) return;
    this.refreshing = true;
    queueMicrotask(() => {
      this.refreshing = false;
      this.refresh();
    });
  }

  private refresh() {
    const { project, snapshot } = this;
    if (!project.root("manuscript")) return;
    const outline = readOutline(project);
    const before = snapshot.outline.nodes;
    const entities = [...outline.nodes.values()].filter((node) => node.kind === "entity");
    const renamed =
      entities.some((node) => !sameNames(node, before.get(node.id))) ||
      entities.length !== [...before.values()].filter((node) => node.kind === "entity").length;
    for (const id of outline.nodes.keys())
      if (!snapshot.words.has(id) && project.node(id)?.body) this.recount(id, 0);
    this.update({
      ready: true,
      name: project.name,
      outline,
      matcher: renamed ? new Matcher(project.entityNames()) : snapshot.matcher,
      manuscriptWords: this.total(outline, snapshot.words),
      comments: project.comments(),
      spellcheck: project.spellcheck,
      revision: snapshot.revision + 1,
    });
  }

  private recount(id: NodeId, after = COUNT_AFTER_MS) {
    this.uncounted.add(id);
    this.countTimer ??= setTimeout(() => this.count(), after);
  }

  private count() {
    this.countTimer = undefined;
    const words = new Map(this.snapshot.words);
    const until = performance.now() + COUNT_SLICE_MS;
    for (const id of this.uncounted) {
      this.uncounted.delete(id);
      words.set(id, countWords(this.project.node(id)?.text ?? ""));
      if (performance.now() > until) break;
    }
    if (this.uncounted.size) this.countTimer = setTimeout(() => this.count(), 0);
    this.update({ words, manuscriptWords: this.total(this.snapshot.outline, words) });
  }

  /** Leaving out a chapter leaves out what is in it. */
  private total(outline: Outline, words: ReadonlyMap<NodeId, number>): number | undefined {
    let sum = 0;
    const add = (parent: NodeId | undefined): boolean =>
      ((parent && outline.nodes.get(parent)?.children) || []).every((id) => {
        const node = outline.nodes.get(id);
        if (!node?.included) return true;
        if (node.kind === "scene") {
          const count = words.get(id);
          if (count === undefined && this.project.node(id)?.body) return false;
          sum += count ?? 0;
        }
        return add(id);
      });
    return add(outline.roots.manuscript) ? sum : undefined;
  }

  editorHistory(id: NodeId) {
    const node = this.project.node(id);
    if (!node) return undefined;
    const { body } = node;
    if (!this.room.canWrite) return body && { body, history: undefined };
    const writable = body ?? node.ensureBody();
    if (!body) this.project.commit();
    return { body: writable, history: this.histories.for(writable) };
  }

  /** Undo in an open editor must not reach into these changes, so its history hears of them first. */
  private rewrite(id: NodeId) {
    const body = this.project.node(id)?.body;
    if (body) this.histories.announce(body);
  }
  restoreVersion(version: Version) {
    this.rewrite(version.node);
    this.project.saveVersion(version.node, "Before restoring");
    this.project.restoreVersion(version);
  }
  /** Text that `rename` offered to change. Saves a version of each scene or note first. */
  replaceName(entity: NodeId, from: string, to: string) {
    const uses = usesOf(this.project, entity, from, to);
    for (const { node } of uses) {
      this.rewrite(node);
      this.project.saveVersion(node, `Before ${from} became ${to}`);
    }
    for (const { node, spans } of uses) this.project.replaceSpans(node, spans);
  }

  rename(id: NodeId, title: string) {
    this.project.edit(id, (node) => node.set("title", title));
  }
  renameProject(name: string) {
    this.project.rename(name);
    this.room.renamed();
  }

  async attach(node: NodeId, file: File) {
    if (!this.room.online) throw new Error("Attach files while you are online.");
    const bytes = await file.arrayBuffer();
    const digest = await crypto.subtle.digest("SHA-256", bytes);
    const sha256 = [...new Uint8Array(digest)]
      .map((byte) => byte.toString(16).padStart(2, "0"))
      .join("");
    const extension = /\.([a-z0-9]{1,8})$/i.exec(file.name)?.[1]?.toLowerCase();
    const path = `${sha256}${extension ? `.${extension}` : ""}`;
    await putAsset(this.id, sha256, bytes);
    this.room.addAsset({ path, sha256, size: file.size });
    this.project.edit(node, (one) =>
      one.addRecord("attachments", {
        name: file.name,
        path,
        mime: file.type || "application/octet-stream",
      }),
    );
  }

  async download(path: string, mime: string): Promise<Blob> {
    const asset = this.snapshot.room.assets.get(path);
    if (!asset) throw new Error("This file hasn’t reached the server yet.");
    return new Blob([await getAsset(this.id, asset.sha256)], { type: mime });
  }
}
