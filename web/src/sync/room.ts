import { decodeImportBlobMeta, type LoroDoc } from "loro-crdt";
import {
  type AssetEntry,
  type ClientMsg,
  MAX_INLINE,
  PROTOCOL_VERSION,
  type ServerMsg,
} from "../../../site/src/server/rooms/protocol";
import { ApiError, getUpdate, listProjects, putUpdate, register } from "./api";
import {
  type Counts,
  countsOf,
  importAll,
  mergeCounts,
  type ProjectMeta,
  type Role,
  type Storage,
  versionOf,
} from "./storage";

const PUSH_AFTER_MS = 300;
const PING_AFTER_MS = 30_000;
const ANSWER_WITHIN_MS = 20_000;
const UPLOAD_WITHIN_MS = 300_000;
const STABLE_AFTER_MS = 30_000;
const BACKOFF_MS = [1_000, 60_000] as const;
const COMPACT_COUNT = 500;
const COMPACT_BYTES = 4 * 1024 * 1024;

export type Status = "connecting" | "live" | "offline" | "signed-out" | "no-access" | "outdated";

export interface Presence {
  device: string;
  name: string;
}
export interface RoomState {
  status: Status;
  role: Role;
  /** The room has sent everything it had at least once, now or on an earlier visit. */
  synced: boolean;
  /** Edits the room doesn't have yet. */
  unsent: boolean;
  /** Set when this browser refuses to store edits; they then live only in this tab. */
  unsaved: string | undefined;
  /** Some updates can't be applied here; they are kept and tried again. */
  stuck: boolean;
  presence: Presence[];
  dictionary: string[];
  assets: ReadonlyMap<string, AssetEntry>;
}

interface Transport {
  open: (url: string) => WebSocket;
  getUpdate: typeof getUpdate;
  putUpdate: typeof putUpdate;
  register: () => Promise<unknown>;
  listProjects: () => Promise<{ id: string }[]>;
}
const BROWSER: Transport = {
  open: (url) => new WebSocket(url),
  getUpdate,
  putUpdate,
  register,
  listProjects,
};

const isOver = (status: Status) =>
  status === "signed-out" || status === "no-access" || status === "outdated";

/** Mirrors crates/wordy-sync/src/cloud/room.rs: one project's live link to its room. */
export class Room {
  state: RoomState;
  /** The newest sequence number the room has delivered or acked. */
  private seq: number;
  /** Delivered, but not applied yet. */
  private unapplied: { seq: number; bytes: Uint8Array }[];
  /** Hearing the whole room again, because what is stored can't be trusted. */
  private replaying: boolean;
  private server: Counts;
  private baseBytes: number;
  private log = { count: 0, bytes: 0, head: 0 };

  private socket: WebSocket | undefined;
  private connection = "";
  private queue: Promise<unknown> = Promise.resolve();
  private inflight: { counts: Counts; size: number } | undefined;
  private own = new Set<number>();
  private attempts = 0;
  private restarting = false;
  private saving = 0;
  private held: { gate: Promise<void>; open: () => void } | undefined;
  private timers: Partial<Record<"push" | "retry" | "ping" | "answer" | "stable", Timer>> = {};
  private readonly stopListening: () => void;
  private closed = false;

  constructor(
    private readonly id: string,
    private readonly doc: LoroDoc,
    private readonly storage: Storage | undefined,
    meta: ProjectMeta | undefined,
    waiting: Uint8Array[],
    private readonly name: () => string,
    private readonly onChange: (state: RoomState) => void,
    private readonly transport: Transport = BROWSER,
  ) {
    this.seq = meta?.seq ?? 0;
    this.server = meta?.server ?? {};
    this.baseBytes = meta?.baseBytes ?? 0;
    this.state = {
      status: "connecting",
      role: meta?.role ?? "reader",
      synced: this.seq > 0,
      unsent: this.behind(),
      unsaved: undefined,
      stuck: waiting.length > 0,
      presence: [],
      dictionary: [],
      assets: new Map(),
    };
    this.unapplied = waiting.map((bytes) => ({ seq: 1, bytes }));
    this.replaying = this.seq > 0 && (!meta?.replayed || this.state.stuck);
    if (this.replaying) {
      this.seq = 0;
      this.server = {};
    }
    this.stopListening = doc.subscribeLocalUpdates((bytes) => this.edited(bytes));
  }

  get online() {
    return this.state.status === "live";
  }
  get canWrite() {
    return this.state.role !== "reader";
  }
  /** Closing the tab now would lose something. */
  get atRisk() {
    return this.behind() && (this.saving > 0 || this.state.unsaved !== undefined);
  }

  private update(change: Partial<RoomState>) {
    if (this.closed) return;
    this.state = { ...this.state, ...change };
    this.onChange(this.state);
  }

  private save(bytes: Uint8Array | undefined, change?: Partial<ProjectMeta>): Promise<void> {
    if (!this.storage) return Promise.resolve();
    this.saving++;
    return this.storage
      .append(this.id, bytes, change)
      .catch((error: unknown) => {
        console.error("Saving in this browser failed", error);
        this.update({ unsaved: error instanceof Error ? error.message : String(error) });
      })
      .finally(() => {
        this.saving--;
      });
  }

  private edited(bytes: Uint8Array) {
    void this.save(bytes);
    if (!this.state.unsent) this.update({ unsent: true });
    this.timers.push ??= setTimeout(() => {
      this.timers.push = undefined;
      this.push();
    }, PUSH_AFTER_MS);
  }

  /** Whether this copy has edits the room is not known to have. */
  private behind(): boolean {
    return Object.entries(countsOf(this.doc.version())).some(
      ([peer, count]) => count > (this.server[peer as keyof Counts] ?? 0),
    );
  }

  /** Stops remote edits from landing, for as long as an input method is composing. */
  hold() {
    if (this.held) return;
    let open = () => {};
    const gate = new Promise<void>((resolve) => {
      open = resolve;
    });
    this.held = { gate, open };
  }
  release() {
    this.held?.open();
    this.held = undefined;
  }

  connect() {
    if (this.closed || this.socket || isOver(this.state.status)) return;
    this.clear("retry");
    this.update({ status: "connecting" });
    this.connection = crypto.randomUUID();
    const scheme = location.protocol === "https:" ? "wss:" : "ws:";
    const url = `${scheme}//${location.host}/parties/project-room/${encodeURIComponent(this.id)}?_pk=${this.connection}`;
    const socket = this.transport.open(url);
    socket.binaryType = "arraybuffer";
    this.socket = socket;
    this.queue = Promise.resolve();
    this.restarting = false;
    let opened = false;
    this.expectAnswer();
    socket.onopen = () => {
      opened = true;
      this.hello();
      this.timers.stable = setTimeout(() => {
        this.attempts = 0;
      }, STABLE_AFTER_MS);
    };
    socket.onmessage = ({ data }: MessageEvent<string | ArrayBuffer>) => {
      if (this.socket !== socket) return;
      this.clear("answer");
      this.keepAlive();
      this.queue = this.queue
        .then(() => (this.socket === socket ? this.receive(data) : undefined))
        .catch((error: unknown) => {
          console.error("Sync stopped; reconnecting", error);
          if (this.socket === socket) this.drop();
        });
      // An answer to our push may still be waiting behind a download.
      if (this.inflight) this.expectAnswer(UPLOAD_WITHIN_MS);
    };
    socket.onclose = ({ code }) => {
      if (this.socket !== socket) return;
      if (code === 4401) return this.finish("signed-out");
      if (code === 4403) return this.finish("no-access");
      if (code === 4426) return this.finish("outdated");
      this.drop(opened);
    };
  }

  private hello() {
    const name = this.name();
    this.send({
      t: "hello",
      version: PROTOCOL_VERSION,
      since: this.seq,
      ...(name && this.canWrite ? { name } : {}),
    });
  }

  /** Tells the server the project's new name. */
  renamed() {
    if (this.online) this.hello();
  }

  reconnectNow = () => {
    if (this.closed || this.socket || isOver(this.state.status)) return;
    this.attempts = 0;
    this.connect();
  };

  private send(message: ClientMsg) {
    this.socket?.send(JSON.stringify(message));
  }

  private clear(...names: (keyof Room["timers"])[]) {
    for (const name of names) {
      clearTimeout(this.timers[name]);
      this.timers[name] = undefined;
    }
  }

  private expectAnswer(within = ANSWER_WITHIN_MS) {
    this.clear("answer");
    this.timers.answer = setTimeout(() => this.drop(), within);
  }

  private keepAlive() {
    this.clear("ping");
    this.timers.ping = setTimeout(() => {
      this.send({ t: "ping" });
      this.expectAnswer();
    }, PING_AFTER_MS);
  }

  private detach() {
    const { socket } = this;
    this.socket = undefined;
    this.inflight = undefined;
    this.own.clear();
    this.clear("answer", "ping", "stable");
    if (socket) {
      socket.onopen = socket.onmessage = socket.onclose = null;
      socket.close();
    }
  }

  private drop(opened = true) {
    this.detach();
    if (this.closed) return;
    this.update({ status: "offline", presence: [] });
    const [least, most] = BACKOFF_MS;
    const wait = Math.min(most, least * 2 ** this.attempts++) * (0.8 + Math.random() * 0.4);
    this.clear("retry");
    this.timers.retry = setTimeout(() => (opened ? this.connect() : void this.recover()), wait);
  }

  /** A refused connection comes without a reason, so ask over HTTP. */
  private async recover() {
    try {
      await this.transport.register();
      const projects = await this.transport.listProjects();
      // A project the room has never seen is created by connecting; any other must be listed.
      if ((this.seq > 0 || this.replaying) && !projects.some(({ id }) => id === this.id))
        return this.finish("no-access");
    } catch (error) {
      if (this.closed || this.socket) return;
      if (error instanceof ApiError && error.status === 401) return this.finish("signed-out");
      return this.drop(false);
    }
    this.connect();
  }

  private finish(status: Status) {
    this.detach();
    this.update({ status, presence: [] });
  }

  close() {
    this.stopListening();
    this.release();
    this.detach();
    this.closed = true;
    this.clear("push", "retry");
  }

  private async receive(data: string | ArrayBuffer) {
    if (typeof data !== "string") {
      const seq = Number(new DataView(data).getBigUint64(0));
      await this.apply(seq, new Uint8Array(data, 8));
      return;
    }
    const message = JSON.parse(data) as ServerMsg;
    switch (message.t) {
      case "welcome": {
        if (message.reset) {
          this.seq = 0;
          this.server = {};
          this.baseBytes = 0;
          await this.storage?.forgetRoom(this.id);
          // It replays nothing to someone who claimed to be ahead, so ask again from the start.
          this.restarting = true;
          this.hello();
          break;
        }
        if (this.replaying && this.seq === 0) await this.storage?.forgetRoom(this.id);
        this.log = { count: message.log_count, bytes: message.log_bytes, head: message.head };
        this.update({
          role: message.role,
          dictionary: message.dictionary,
          assets: new Map(message.assets.map((asset) => [asset.path, asset])),
        });
        await this.save(undefined, { role: message.role });
        break;
      }
      case "blob":
        if (this.own.delete(message.seq)) await this.advance(message.seq, message.size);
        else await this.apply(message.seq, await this.transport.getUpdate(this.id, message.seq));
        break;
      case "synced":
        if (this.restarting) {
          this.restarting = false;
          break;
        }
        this.replaying = false;
        await this.save(undefined, { replayed: true });
        this.update({ status: "live", synced: true, unsent: this.behind() });
        this.push();
        break;
      case "ack": {
        const sent = this.inflight;
        this.inflight = undefined;
        this.own.add(message.seq);
        if (!sent) break;
        this.server = mergeCounts(this.server, sent.counts);
        await this.save(undefined, { server: sent.counts });
        this.update({ unsent: this.behind() });
        this.push();
        break;
      }
      case "base_moved":
        this.log = { ...this.log, count: 1, bytes: 0 };
        break;
      case "role":
        this.update({ role: message.role });
        await this.save(undefined, { role: message.role });
        this.push();
        break;
      case "presence":
        this.update({ presence: message.devices });
        break;
      case "dictionary":
        this.update({
          dictionary: [...new Set([...this.state.dictionary, ...message.words])].sort(),
        });
        break;
      case "asset":
        this.noteAsset(message);
        break;
      case "error":
        console.warn("The project room said:", message.message);
        break;
      case "pong":
        break;
    }
  }

  private noteAsset({ path, sha256, size }: AssetEntry) {
    this.update({ assets: new Map(this.state.assets).set(path, { path, sha256, size }) });
  }

  addAsset(entry: AssetEntry) {
    this.send({ t: "asset", ...entry });
    this.noteAsset(entry);
  }

  addWord(word: string) {
    this.send({ t: "dictionary", words: [word] });
    this.update({ dictionary: [...this.state.dictionary, word].sort() });
  }

  private async advance(seq: number, size: number) {
    this.log = {
      head: Math.max(this.log.head, seq),
      count: this.log.count + 1,
      bytes: this.log.bytes + size,
    };
    this.seq = Math.max(this.seq, seq);
    await this.save(undefined, { seq: this.cursor() });
  }

  /** How far the room may count as received here: never past an update that isn't stored. */
  private cursor(): number {
    if (this.state.unsaved !== undefined) return 0;
    return Math.min(this.seq, ...this.unapplied.map(({ seq }) => seq - 1));
  }

  private async apply(seq: number, bytes: Uint8Array) {
    if (this.own.delete(seq)) return this.advance(seq, bytes.length);
    if (seq <= this.seq) return;
    await this.held?.gate;
    this.seq = seq;
    this.log = {
      head: Math.max(this.log.head, seq),
      // While catching up, the welcome message has already counted these.
      count: this.log.count + (this.online ? 1 : 0),
      bytes: this.log.bytes + (this.online ? bytes.length : 0),
    };
    const before = this.doc.opCount();
    const tried = [...this.unapplied, { seq, bytes }];
    const left = importAll(
      this.doc,
      tried.map((update) => update.bytes),
    );
    const changed = this.doc.opCount() !== before;
    this.unapplied = tried.filter((update) => left.includes(update.bytes));
    const landed = tried.filter((update) => !left.includes(update.bytes));
    // In any order, as an edit can land before the one it builds on is counted.
    while (landed.filter((update) => this.learn(update.bytes)).length);
    for (const update of landed) {
      const last = update === landed.at(-1);
      await this.save(
        changed ? update.bytes : undefined,
        last ? { seq: this.cursor(), server: this.server, baseBytes: this.baseBytes } : {},
      );
    }
    const stuck = this.unapplied.length > 0;
    if (this.state.stuck !== stuck) this.update({ stuck });
    if (this.online && this.state.unsent !== this.behind()) this.update({ unsent: this.behind() });
  }

  /** Counts what an applied update shows the room to hold. Returns whether that was news. */
  private learn(bytes: Uint8Array): boolean {
    const { partialStartVersionVector, partialEndVersionVector, mode } = decodeImportBlobMeta(
      bytes,
      false,
    );
    const whole = mode === "snapshot" || mode === "shallow-snapshot";
    if (whole) this.baseBytes = bytes.length;
    const start = countsOf(partialStartVersionVector);
    const known = (counts: Counts, peer: string) => counts[peer as keyof Counts] ?? 0;
    const news = Object.entries(countsOf(partialEndVersionVector)).filter(
      ([peer, end]) =>
        end > known(this.server, peer) && (whole || known(start, peer) <= known(this.server, peer)),
    );
    this.server = mergeCounts(this.server, Object.fromEntries(news) as Counts);
    return news.length > 0;
  }

  private push() {
    if (!this.online || !this.canWrite || this.inflight) return;
    if (!this.behind()) return this.compact();
    this.doc.commit();
    const bytes = this.unsentBytes();
    this.inflight = { counts: countsOf(this.doc.version()), size: bytes.length };
    if (bytes.length > MAX_INLINE) this.upload(bytes);
    else {
      this.socket?.send(bytes as BufferSource);
      this.expectAnswer();
    }
  }

  private unsentBytes(): Uint8Array {
    if (Object.keys(this.server).length && !this.doc.isShallow())
      return this.doc.export({ mode: "update", from: versionOf(this.server) });
    return this.doc.export({ mode: "snapshot" });
  }

  private upload(bytes: Uint8Array, snapshotAt?: number) {
    const { socket } = this;
    this.expectAnswer(UPLOAD_WITHIN_MS);
    this.transport
      .putUpdate(this.id, this.connection, bytes, snapshotAt)
      .catch((error: unknown) => {
        console.error("Upload failed", error);
        if (this.socket === socket) this.drop();
      });
  }

  /** Replaces the room's long list of updates by one snapshot, so new devices open quickly. */
  private compact() {
    const { count, bytes, head } = this.log;
    if (head !== this.seq || this.unapplied.length) return;
    if (count < COMPACT_COUNT && bytes < Math.max(COMPACT_BYTES, 2 * this.baseBytes)) return;
    const snapshot = this.doc.export({ mode: "snapshot" });
    this.log = { count: 0, bytes: 0, head };
    this.baseBytes = snapshot.length;
    this.inflight = { counts: countsOf(this.doc.version()), size: snapshot.length };
    this.upload(snapshot, head);
  }
}

type Timer = ReturnType<typeof setTimeout>;
