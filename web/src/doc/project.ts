import {
  type Delta,
  decodeFrontiers,
  encodeFrontiers,
  LoroDoc,
  LoroMap,
  type LoroList,
  LoroText,
  type LoroTree,
  type LoroTreeNode,
  type Value,
} from "loro-crdt";
import { ulid } from "ulid";
import type { EntityNames } from "./mentions";
import {
  configureTextStyles,
  hasBody,
  type Kind,
  type NodeId,
  parseKind,
  parseSpace,
  parseStatus,
  SCHEMA_VERSION,
  SPACE_LABELS,
  SPACES,
  type Space,
  type Status,
} from "./schema";

export type BodyDelta = Delta<string>[];

export interface Relation {
  to: NodeId;
  kind: string;
  note: string;
}
export interface Attachment {
  name: string;
  path: string;
  mime: string;
}
export interface Comment {
  id: string;
  text: string;
  created: number;
  resolved: boolean;
  node?: string;
}
export interface Goals {
  daily?: number;
  manuscript?: number;
  deadline?: string;
}
export interface Session {
  date: string;
  start: number;
  end: number;
  seconds: number;
}
export interface Task {
  id: string;
  text: string;
  done: boolean;
  created: number;
  node?: NodeId;
}
export interface Version {
  id: string;
  node: NodeId;
  label: string;
  created: number;
  frontiers: Uint8Array;
}

const META = { origin: "meta" };
export const bodyOrigin = (body: LoroText) => `body:${body.id}`;

const asString = (value: unknown) => (typeof value === "string" ? value : undefined);
const asNumber = (value: unknown) => (typeof value === "number" ? Math.trunc(value) : undefined);
const asMap = (value: unknown) => (value instanceof LoroMap ? value : undefined);
const asText = (value: unknown) => (value instanceof LoroText ? value : undefined);
const byKey =
  <T>(...keys: ((item: T) => string | number)[]) =>
  (a: T, b: T) => {
    for (const key of keys) {
      const [x, y] = [key(a), key(b)];
      if (x !== y) return x < y ? -1 : 1;
    }
    return 0;
  };

export function newDoc(): LoroDoc {
  const doc = new LoroDoc();
  doc.setRecordTimestamp(true);
  configureTextStyles(doc);
  return doc;
}

export class ProjectNode {
  readonly id: NodeId;
  private readonly data: LoroMap;

  constructor(private readonly node: LoroTreeNode) {
    this.id = node.id;
    this.data = node.data as LoroMap;
  }

  get kind(): Kind {
    return parseKind(this.data.get("kind")) ?? "note";
  }
  get space(): Space {
    return parseSpace(this.data.get("space")) ?? "notes";
  }
  get title(): string {
    return asString(this.data.get("title")) ?? "";
  }
  get status(): Status {
    return parseStatus(this.data.get("status")) ?? "draft";
  }
  get wordGoal(): number | undefined {
    return asNumber(this.data.get("word_goal"));
  }
  get included(): boolean {
    return this.data.get("include_in_compile") !== false;
  }
  get template(): string | undefined {
    return asString(this.data.get("template"));
  }
  get tags(): string[] {
    return this.strings("tags");
  }
  get aliases(): string[] {
    return this.strings("aliases");
  }
  get fields(): Record<string, string> {
    const fields = asMap(this.data.get("fields"))?.toJSON() ?? {};
    return Object.fromEntries(
      Object.entries(fields).filter((entry): entry is [string, string] => !!asString(entry[1])),
    );
  }
  get relations(): Relation[] {
    return this.records("relations").map((record) => ({
      to: record.to as NodeId,
      kind: asString(record.kind) ?? "",
      note: asString(record.note) ?? "",
    }));
  }
  get attachments(): Attachment[] {
    return this.records("attachments").map((record) => ({
      name: asString(record.name) ?? "",
      path: asString(record.path) ?? "",
      mime: asString(record.mime) ?? "",
    }));
  }
  get body(): LoroText | undefined {
    return asText(this.data.get("body"));
  }
  get text(): string {
    return (this.body?.toString() ?? "").replace(/\n$/, "");
  }
  get parent(): NodeId | undefined {
    return this.node.parent()?.id;
  }
  get children(): NodeId[] {
    return (this.node.children() ?? []).map((child) => child.id);
  }

  set(key: string, value: Value) {
    this.data.set(key, value);
  }
  unset(key: string) {
    if (this.data.get(key) !== undefined) this.data.delete(key);
  }
  ensureBody(): LoroText {
    return this.data.ensureMergeableText("body");
  }
  setField(key: string, value: string) {
    const fields = this.data.ensureMergeableMap("fields");
    if (value) fields.set(key, value);
    else if (fields.get(key) !== undefined) fields.delete(key);
  }
  addTo(list: "tags" | "aliases", value: string) {
    if (!this.strings(list).includes(value)) this.list(list).push(value);
  }
  removeFrom(list: "tags" | "aliases", value: string) {
    this.removeAt(list, this.strings(list).indexOf(value));
  }
  addRecord(list: "relations" | "attachments", record: Relation | Attachment) {
    this.list(list).push({ ...record });
  }
  removeAt(key: string, index: number) {
    const list = this.list(key);
    if (index >= 0 && index < list.length) list.delete(index, 1);
  }

  copyFrom(source: ProjectNode) {
    for (const key of ["status", "word_goal", "include_in_compile", "template"]) {
      const value = source.data.get(key);
      if (value !== undefined) this.data.set(key, value as Value);
    }
    for (const tag of source.tags) this.addTo("tags", tag);
    for (const alias of source.aliases) this.addTo("aliases", alias);
    for (const [key, value] of Object.entries(source.fields)) this.setField(key, value);
    for (const relation of source.relations) this.addRecord("relations", relation);
    for (const attachment of source.attachments) this.addRecord("attachments", attachment);
    if (source.body) replaceBody(this.ensureBody(), source.body.toDelta());
  }

  private list(key: string): LoroList {
    return this.data.ensureMergeableList(key);
  }
  private values(key: string): unknown[] {
    const list = this.data.get(key);
    return list && typeof list === "object" && "toArray" in list
      ? (list as LoroList).toArray()
      : [];
  }
  private strings(key: string): string[] {
    return this.values(key).filter((value): value is string => typeof value === "string");
  }
  private records(key: string): Record<string, unknown>[] {
    return this.values(key).filter(
      (value): value is Record<string, unknown> => !!value && typeof value === "object",
    );
  }
}

export function replaceBody(body: LoroText, delta: BodyDelta) {
  if (body.length) body.delete(0, body.length);
  body.applyDelta(delta);
}

export class Project {
  constructor(readonly doc: LoroDoc) {}

  static create(name: string, id: string = ulid()): Project {
    const project = new Project(newDoc());
    project.info.set("name", name);
    project.info.set("created", Date.now());
    project.info.set("schema", SCHEMA_VERSION);
    project.info.set("id", id);
    project.info.ensureMergeableMap("settings");
    project.ensureRoots();
    return project;
  }

  get tree(): LoroTree {
    return this.doc.getTree("nodes");
  }
  private get info(): LoroMap {
    return this.doc.getMap("project");
  }
  private get settings(): LoroMap | undefined {
    return asMap(this.info.get("settings"));
  }

  commit() {
    this.doc.commit(META);
  }

  /** Call only once everything the server holds is imported, or devices end up with rival roots. */
  ensureRoots() {
    for (const space of SPACES) {
      for (const kind of ["root", "trash"] as const) {
        const [keep, ...extras] = this.rootsMatching(space, kind);
        if (!keep) {
          this.describe(
            this.tree.createNode().id,
            kind,
            space,
            kind === "root" ? SPACE_LABELS[space] : "Trash",
          );
          continue;
        }
        for (const extra of extras) {
          for (const child of this.children(extra)) this.tree.move(child, keep);
          this.tree.delete(extra);
        }
      }
    }
    this.commit();
  }

  private rootsMatching(space: Space, kind: Kind): NodeId[] {
    const order = (id: NodeId) => {
      const [counter, peer] = id.split("@") as [string, string];
      return { counter: Number(counter), peer: BigInt(peer) };
    };
    return this.tree
      .roots()
      .filter((root) => root.data.get("kind") === kind && root.data.get("space") === space)
      .map((root) => root.id)
      .sort((a, b) => {
        const [x, y] = [order(a), order(b)];
        return x.peer === y.peer ? x.counter - y.counter : x.peer < y.peer ? -1 : 1;
      });
  }

  private describe(id: NodeId, kind: Kind, space: Space, title: string) {
    const node = this.mustGet(id);
    node.set("kind", kind);
    node.set("space", space);
    node.set("title", title);
    node.set("created", Date.now());
  }

  get id(): string {
    return asString(this.info.get("id")) ?? "";
  }
  get name(): string {
    return asString(this.info.get("name")) ?? "Untitled";
  }
  rename(name: string) {
    this.info.set("name", name);
    this.commit();
  }

  root(space: Space): NodeId | undefined {
    return this.rootsMatching(space, "root")[0];
  }
  trash(space: Space): NodeId | undefined {
    return this.rootsMatching(space, "trash")[0];
  }

  node(id: NodeId): ProjectNode | undefined {
    if (!this.tree.has(id) || this.tree.isNodeDeleted(id)) return undefined;
    const node = this.tree.getNodeByID(id);
    return node && new ProjectNode(node);
  }
  private mustGet(id: NodeId): ProjectNode {
    const node = this.node(id);
    if (!node) throw new Error(`There is no item ${id}`);
    return node;
  }
  children(parent: NodeId): NodeId[] {
    return this.node(parent)?.children ?? [];
  }

  *walk(parent: NodeId | undefined): Generator<ProjectNode> {
    if (!parent) return;
    for (const id of this.children(parent)) {
      const node = this.node(id);
      if (!node) continue;
      yield node;
      yield* this.walk(id);
    }
  }
  *liveNodes(): Generator<ProjectNode> {
    for (const space of SPACES) yield* this.walk(this.root(space));
  }

  edit(id: NodeId, change: (node: ProjectNode) => void) {
    change(this.mustGet(id));
    this.commit();
  }

  createNode(parent: NodeId, kind: Kind, title: string, after?: NodeId): NodeId {
    const id = this.insertNode(parent, kind, title);
    if (after) this.place(id, after, "after");
    this.commit();
    return id;
  }

  private insertNode(parent: NodeId, kind: Kind, title: string): NodeId {
    const id = this.tree.createNode(parent).id;
    this.describe(id, kind, this.mustGet(parent).space, title);
    const node = this.mustGet(id);
    if (kind === "scene") {
      node.set("status", "draft");
      node.set("include_in_compile", true);
    }
    if (hasBody(kind)) {
      const body = node.ensureBody();
      if (!body.length) body.insert(0, "\n");
    }
    return id;
  }

  isWithin(id: NodeId, ancestor: NodeId): boolean {
    for (let at: NodeId | undefined = id; at; at = this.node(at)?.parent)
      if (at === ancestor) return true;
    return false;
  }

  moveNode(id: NodeId, target: NodeId, where: "before" | "after" | "inside") {
    if (this.isWithin(target, id)) return;
    if (where === "inside") this.tree.move(id, target);
    else this.place(id, target, where);
    this.commit();
  }

  private place(id: NodeId, sibling: NodeId, where: "before" | "after") {
    const node = this.tree.getNodeByID(id)!;
    const other = this.tree.getNodeByID(sibling)!;
    if (where === "before") node.moveBefore(other);
    else node.moveAfter(other);
  }

  duplicateNode(id: NodeId): NodeId {
    const source = this.mustGet(id);
    const copy = this.copyInto(source, source.parent!, `${source.title} copy`);
    this.place(copy, id, "after");
    this.commit();
    return copy;
  }

  private copyInto(source: ProjectNode, parent: NodeId, title: string): NodeId {
    const id = this.insertNode(parent, source.kind, title);
    this.mustGet(id).copyFrom(source);
    for (const child of source.children) {
      const node = this.mustGet(child);
      this.copyInto(node, id, node.title);
    }
    return id;
  }

  trashNode(id: NodeId) {
    this.tree.move(id, this.trash(this.mustGet(id).space));
    this.commit();
  }
  restoreNode(id: NodeId) {
    this.tree.move(id, this.root(this.mustGet(id).space));
    this.commit();
  }
  deleteNode(id: NodeId) {
    this.tree.delete(id);
    this.commit();
  }

  entityNames(): EntityNames[] {
    return [...this.liveNodes()]
      .filter((node) => node.kind === "entity")
      .map((node) => ({ id: node.id, names: [node.title, ...node.aliases] }));
  }

  /** Bodies that link to `entity` with exactly `text`, and how often. */
  linkedMentions(entity: NodeId, text: string): { node: NodeId; count: number }[] {
    return [...this.liveNodes()].flatMap((node) => {
      const count = node.body ? linkSpans(node.body, entity, text).length : 0;
      return count ? [{ node: node.id, count }] : [];
    });
  }

  replaceLinkedMentions(entity: NodeId, from: string, to: string) {
    for (const { node } of this.linkedMentions(entity, from)) {
      const body = this.mustGet(node).ensureBody();
      for (const span of linkSpans(body, entity, from).reverse()) {
        body.delete(span.from, span.to - span.from);
        body.insert(span.from, to);
        body.mark({ start: span.from, end: span.from + to.length }, "link", entity);
      }
      this.doc.commit({ origin: bodyOrigin(body) });
    }
  }

  get goals(): Goals {
    const positive = (key: string) => {
      const value = asNumber(this.settings?.get(key));
      return value && value > 0 ? value : undefined;
    };
    const deadline = asString(this.settings?.get("deadline"))?.trim();
    return {
      daily: positive("daily_goal"),
      manuscript: positive("manuscript_goal"),
      deadline: deadline && isDate(deadline) ? deadline : undefined,
    };
  }
  setGoals({ daily, manuscript, deadline }: Goals) {
    this.setSetting("daily_goal", daily);
    this.setSetting("manuscript_goal", manuscript);
    this.setSetting("deadline", deadline);
    this.commit();
  }
  get spellcheck(): boolean {
    return this.settings?.get("spellcheck") !== false;
  }
  setSpellcheck(on: boolean) {
    this.setSetting("spellcheck", on ? undefined : false);
    this.commit();
  }
  private setSetting(key: string, value: Value) {
    const settings = this.info.ensureMergeableMap("settings");
    if (value !== undefined) settings.set(key, value);
    else if (settings.get(key) !== undefined) settings.delete(key);
  }

  private records(name: string): [id: string, record: LoroMap][] {
    const map = this.doc.getMap(name);
    return map.keys().flatMap((id: string) => {
      const record = asMap(map.get(id));
      return record ? [[id, record] as [string, LoroMap]] : [];
    });
  }
  private record(name: string, id: string): LoroMap | undefined {
    return asMap(this.doc.getMap(name).get(id));
  }
  private addRecord(name: string, values: Record<string, Value>, id: string = ulid()): string {
    const record = this.doc.getMap(name).setContainer(id, new LoroMap());
    for (const [key, value] of Object.entries(values))
      if (value !== undefined) record.set(key, value);
    this.commit();
    return id;
  }
  private setRecord(name: string, id: string, key: string, value: Value) {
    this.record(name, id)?.set(key, value);
    this.commit();
  }
  private removeRecord(name: string, id: string) {
    this.doc.getMap(name).delete(id);
    this.commit();
  }

  comments(): Comment[] {
    return this.records("comments")
      .map(([id, record]) => ({
        id,
        text: asString(record.get("text")) ?? "",
        created: asNumber(record.get("created")) ?? 0,
        resolved: record.get("resolved") === true,
        node: asString(record.get("node")),
      }))
      .sort(byKey((comment) => comment.created));
  }
  addComment(node: NodeId, text: string): string {
    return this.addRecord("comments", { text, created: Date.now(), resolved: false, node });
  }
  setCommentText(id: string, text: string) {
    this.setRecord("comments", id, "text", text);
  }
  resolveComment(id: string, resolved: boolean) {
    this.setRecord("comments", id, "resolved", resolved);
  }
  removeComment(id: string) {
    this.removeRecord("comments", id);
  }

  tasks(): Task[] {
    return this.records("tasks")
      .map(([id, record]) => ({
        id,
        text: asString(record.get("text")) ?? "",
        done: record.get("done") === true,
        created: asNumber(record.get("created")) ?? 0,
        node: asString(record.get("node")) as NodeId | undefined,
      }))
      .sort(
        byKey(
          (task) => task.created,
          (task) => task.id,
        ),
      );
  }
  addTask(text: string, node?: NodeId): string {
    return this.addRecord("tasks", { text, done: false, created: Date.now(), node });
  }
  setTaskDone(id: string, done: boolean) {
    this.setRecord("tasks", id, "done", done);
  }
  setTaskText(id: string, text: string) {
    this.setRecord("tasks", id, "text", text);
  }
  removeTask(id: string) {
    this.removeRecord("tasks", id);
  }

  sessions(): Session[] {
    return this.records("sessions")
      .filter(([date]) => isDate(date))
      .map(([date, record]) => readSession(date, record))
      .sort(byKey((session) => session.date));
  }
  updateSession(date: string, start: number, end: number, addSeconds: number) {
    if (!this.record("sessions", date))
      this.addRecord("sessions", { words_start: start, words_end: start, seconds: 0 }, date);
    const record = this.record("sessions", date)!;
    record.set("words_end", end);
    if (addSeconds > 0) record.set("seconds", readSession(date, record).seconds + addSeconds);
    this.commit();
  }

  versions(node: NodeId): Version[] {
    return this.records("versions")
      .flatMap(([id, record]) => {
        const frontiers = record.get("frontiers");
        if (record.get("node") !== node || !(frontiers instanceof Uint8Array)) return [];
        const label = asString(record.get("label")) ?? "";
        return [{ id, node, label, created: asNumber(record.get("created")) ?? 0, frontiers }];
      })
      .sort(
        byKey(
          (version) => -version.created,
          (version) => version.id,
        ),
      );
  }
  saveVersion(node: NodeId, label: string): string {
    this.commit();
    const frontiers = encodeFrontiers(this.doc.frontiers());
    return this.addRecord("versions", { node, label, created: Date.now(), frontiers });
  }
  removeVersion(id: string) {
    this.removeRecord("versions", id);
  }
  /** Throws when the history the version points at has been pruned. */
  versionBody(version: Version): { text: string; delta: BodyDelta } {
    const { body } = this.mustGet(version.node);
    const past = this.doc.forkAt(decodeFrontiers(version.frontiers));
    const text = body && asText(past.getContainerById(body.id));
    return { text: text?.toString() ?? "", delta: text?.toDelta() ?? [] };
  }
  restoreVersion(version: Version) {
    const { delta } = this.versionBody(version);
    const body = this.mustGet(version.node).ensureBody();
    replaceBody(body, delta.length ? delta : [{ insert: "\n" }]);
    this.doc.commit({ origin: bodyOrigin(body) });
  }
}

export function linkSpans(body: LoroText, entity: NodeId, text: string) {
  const want = text.trim().toLowerCase();
  const spans: { from: number; to: number; text: string }[] = [];
  let at = 0;
  for (const part of body.toDelta()) {
    if (part.insert === undefined) continue;
    const to = at + part.insert.length;
    if (part.attributes?.link === entity) {
      const last = spans.at(-1);
      if (last?.to === at) {
        last.to = to;
        last.text += part.insert;
      } else spans.push({ from: at, to, text: part.insert });
    }
    at = to;
  }
  return want ? spans.filter((span) => span.text.trim().toLowerCase() === want) : [];
}

function readSession(date: string, record: LoroMap): Session {
  const start = asNumber(record.get("words_start")) ?? 0;
  return {
    date,
    start,
    end: asNumber(record.get("words_end")) ?? start,
    seconds: asNumber(record.get("seconds")) ?? 0,
  };
}

const isDate = (text: string) =>
  /^\d{4}-\d{2}-\d{2}$/.test(text) && !Number.isNaN(Date.parse(text));
