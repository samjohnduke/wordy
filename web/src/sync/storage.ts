import { type LoroDoc, type PeerID, VersionVector } from "loro-crdt";
import type { Identity } from "../../../site/src/server/rooms/protocol";
import { newDoc } from "../doc/project";

export type Role = Identity["role"];
export type Counts = Record<PeerID, number>;

export interface ProjectMeta {
  id: string;
  name: string;
  role: Role;
  /** The newest room sequence number whose effects are stored here. */
  seq: number;
  /** What the room is known to hold, by peer. */
  server: Counts;
  baseBytes: number;
  /** Without it `seq` and `server` may count updates that never landed here. */
  replayed?: boolean;
}

export interface Stored {
  doc: LoroDoc;
  meta: ProjectMeta | undefined;
  /** Updates that are stored but build on an edit that isn't. */
  waiting: Uint8Array[];
}

const COMPACT_AFTER = 60;

const request = <T>(of: IDBRequest<T>) =>
  new Promise<T>((resolve, reject) => {
    of.onsuccess = () => resolve(of.result);
    of.onerror = () => reject(of.error);
  });

const finished = (tx: IDBTransaction) =>
  new Promise<void>((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onerror = tx.onabort = () => reject(tx.error ?? new Error("The browser stopped saving"));
  });

export function mergeCounts(into: Counts, from: Counts): Counts {
  const merged = { ...into };
  for (const [peer, count] of Object.entries(from) as [PeerID, number][])
    merged[peer] = Math.max(merged[peer] ?? 0, count);
  return merged;
}
export const countsOf = (version: VersionVector) => Object.fromEntries(version.toJSON()) as Counts;
export const versionOf = (counts: Counts) =>
  new VersionVector(new Map(Object.entries(counts) as [PeerID, number][]));

/** Imports what it can and returns the rest: updates that can't be read or that miss an edit. */
export function importAll(doc: LoroDoc, updates: Uint8Array[]): Uint8Array[] {
  if (!updates.length) return [];
  try {
    if (!doc.importBatch(updates).pending) return [];
  } catch (error) {
    console.warn("Importing one by one", error);
  }
  let left = updates;
  for (;;) {
    const tried = left.length;
    left = left.filter((bytes) => {
      try {
        return !!doc.import(bytes).pending;
      } catch (error) {
        console.warn("Could not import an update", error);
        return true;
      }
    });
    if (!left.length || left.length === tried) return left;
  }
}

/** This browser's copy of one account's projects. */
export class Storage {
  private constructor(private readonly db: IDBDatabase) {}

  static async open(userId: string): Promise<Storage> {
    const opening = indexedDB.open(`wordy-${userId}`, 1);
    opening.onupgradeneeded = () => {
      opening.result.createObjectStore("projects", { keyPath: "id" });
      opening.result.createObjectStore("snapshots");
      opening.result
        .createObjectStore("updates", { autoIncrement: true })
        .createIndex("project", "id");
    };
    const db = await request(opening);
    db.onversionchange = () => db.close();
    return new Storage(db);
  }

  close() {
    this.db.close();
  }

  private write(...stores: string[]) {
    return this.db.transaction(stores, "readwrite", { durability: "strict" });
  }

  projects(): Promise<ProjectMeta[]> {
    return request(this.db.transaction("projects").objectStore("projects").getAll());
  }

  async load(id: string): Promise<Stored> {
    const tx = this.write("projects", "snapshots", "updates");
    const done = finished(tx);
    const updates = tx.objectStore("updates");
    const index = updates.index("project");
    const [meta, snapshot, keys, rows] = await Promise.all([
      request<ProjectMeta | undefined>(tx.objectStore("projects").get(id)),
      request<Uint8Array | undefined>(tx.objectStore("snapshots").get(id)),
      request(index.getAllKeys(id)),
      request<{ bytes: Uint8Array }[]>(index.getAll(id)),
    ]);
    const doc = newDoc();
    if (snapshot) doc.import(snapshot);
    const waiting = importAll(
      doc,
      rows.map((row) => row.bytes),
    );
    // Same transaction as the read, so another tab can't add an update that this would drop.
    if (keys.length >= COMPACT_AFTER && !waiting.length) {
      tx.objectStore("snapshots").put(doc.export({ mode: "snapshot" }), id);
      for (const key of keys) updates.delete(key);
    }
    await done;
    return { doc, meta, waiting };
  }

  async create(meta: ProjectMeta, snapshot: Uint8Array) {
    const tx = this.write("projects", "snapshots");
    tx.objectStore("projects").put(meta);
    tx.objectStore("snapshots").put(snapshot, meta.id);
    await finished(tx);
  }

  /** Stores an update and what it says about the room together, so neither outlives the other. */
  async append(id: string, bytes: Uint8Array | undefined, change: Partial<ProjectMeta> = {}) {
    const tx = this.write("projects", "updates");
    const done = finished(tx);
    if (bytes) tx.objectStore("updates").add({ id, bytes });
    const projects = tx.objectStore("projects");
    const stored = await request<ProjectMeta | undefined>(projects.get(id));
    const meta: ProjectMeta = stored ?? {
      id,
      name: "",
      role: "reader",
      seq: 0,
      server: {},
      baseBytes: 0,
    };
    projects.put({
      ...meta,
      ...change,
      seq: Math.max(meta.seq, change.seq ?? 0),
      server: mergeCounts(meta.server, change.server ?? {}),
    });
    await done;
  }

  /** The room lost its history: everything here has to be sent again. */
  async forgetRoom(id: string) {
    const tx = this.write("projects");
    const done = finished(tx);
    const projects = tx.objectStore("projects");
    const meta = await request<ProjectMeta | undefined>(projects.get(id));
    if (meta) projects.put({ ...meta, seq: 0, server: {}, baseBytes: 0 });
    await done;
  }

  async remove(id: string) {
    const tx = this.write("projects", "snapshots", "updates");
    const done = finished(tx);
    tx.objectStore("projects").delete(id);
    tx.objectStore("snapshots").delete(id);
    const updates = tx.objectStore("updates");
    for (const key of await request(updates.index("project").getAllKeys(id))) updates.delete(key);
    await done;
  }
}
