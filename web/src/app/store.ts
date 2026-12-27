import { store as remember } from "./prefs";
import type { LoroDoc, LoroEventBatch } from "loro-crdt";
import { localDate } from "../doc/dates";
import { Matcher } from "../doc/mentions";
import {
  type Comment,
  type Goals,
  Project,
  type Session,
  type Task,
  type Version,
} from "../doc/project";
import type { NodeId } from "../doc/schema";
import { countWords } from "../doc/words";
import { Histories } from "../editor/history";
import { getAsset, putAsset } from "../sync/api";
import { Room, type RoomState } from "../sync/room";
import type { ProjectMeta, Storage } from "../sync/storage";
import { descend, EMPTY_OUTLINE, type Outline, type OutlineNode, readOutline } from "./outline";

const SESSION_IDLE_MS = 60_000;
const SESSION_FLUSH_MS = 10_000;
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
  tasks: Task[];
  sessions: Session[];
  goals: Goals;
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
  private session = { date: "", start: 0, last: 0, activeMs: 0, dirty: false };
  private readonly stop: (() => void)[] = [];

  constructor(
    readonly id: string,
    doc: LoroDoc,
    storage: Storage | undefined,
    meta: ProjectMeta | undefined,
  ) {
    this.project = new Project(doc);
    this.histories = new Histories(doc);
    this.room = new Room(
      id,
      doc,
      storage,
      meta,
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
      tasks: [],
      sessions: [],
      goals: {},
      spellcheck: true,
      revision: 0,
      room: this.room.state,
    };
    this.refresh();
  }

  start() {
    this.stop.push(this.project.doc.subscribe((batch) => this.changed(batch)));
    const flush = () => this.flushSession();
    const visible = () => {
      if (document.visibilityState === "visible") this.room.reconnectNow();
      else flush();
    };
    const leaving = (event: BeforeUnloadEvent) => {
      // Before `flush`, whose own save would otherwise count as work at risk.
      if (this.room.atRisk) event.preventDefault();
      flush();
    };
    window.addEventListener("online", this.room.reconnectNow);
    window.addEventListener("beforeunload", leaving);
    window.addEventListener("pagehide", flush);
    document.addEventListener("visibilitychange", visible);
    const timer = setInterval(flush, SESSION_FLUSH_MS);
    this.stop.push(() => {
      window.removeEventListener("online", this.room.reconnectNow);
      window.removeEventListener("beforeunload", leaving);
      window.removeEventListener("pagehide", flush);
      document.removeEventListener("visibilitychange", visible);
      clearInterval(timer);
    });
    this.room.connect();
  }

  close() {
    this.flushSession();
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
    if (arrived && room.role !== "reader" && this.project.root("manuscript"))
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
      tasks: project.tasks(),
      sessions: project.sessions(),
      goals: project.goals,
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

  private total(outline: Outline, words: ReadonlyMap<NodeId, number>): number | undefined {
    let sum = 0;
    for (const { id, kind, included } of descend(outline, outline.roots.manuscript)) {
      if (kind !== "scene" || !included) continue;
      const count = words.get(id);
      if (count === undefined) {
        if (this.project.node(id)?.body) return undefined;
        continue;
      }
      sum += count;
    }
    return sum;
  }

  /** Counts all outstanding text now, for a total that must be right. */
  private countNow(): number | undefined {
    clearTimeout(this.countTimer);
    while (this.uncounted.size) this.count();
    this.countTimer = undefined;
    return this.snapshot.manuscriptWords;
  }

  /** Call before the first edit lands, so the day starts at the count from before it. */
  private beginDay(date: string) {
    const stored = this.project.sessions().find((session) => session.date === date);
    const start = stored?.start ?? this.countNow() ?? 0;
    this.session = { date, start, last: 0, activeMs: 0, dirty: false };
  }

  /** Follows `snapshot.manuscriptWords`, so read it wherever that is watched. */
  writtenToday(date = localDate()): number {
    const { sessions, manuscriptWords } = this.snapshot;
    const start =
      this.session.date === date
        ? this.session.start
        : sessions.find((session) => session.date === date)?.start;
    return Math.max((manuscriptWords ?? 0) - (start ?? manuscriptWords ?? 0), 0);
  }

  wrote() {
    const now = Date.now();
    const date = localDate();
    if (this.session.date !== date) {
      this.flushSession();
      this.beginDay(date);
    }
    const gap = now - this.session.last;
    if (this.session.last && gap <= SESSION_IDLE_MS) this.session.activeMs += gap;
    this.session.last = now;
    this.session.dirty = true;
  }

  flushSession() {
    const { session } = this;
    if (!session.dirty || !this.room.canWrite) return;
    const words = this.countNow();
    if (words === undefined) return;
    const seconds = Math.floor(session.activeMs / 1000);
    session.activeMs -= seconds * 1000;
    session.dirty = false;
    this.project.updateSession(session.date, session.start, words, seconds);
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
  renameMentions(entity: NodeId, from: string, to: string) {
    for (const { node } of this.project.linkedMentions(entity, from)) this.rewrite(node);
    this.project.replaceLinkedMentions(entity, from, to);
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
