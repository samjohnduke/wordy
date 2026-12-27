import type { AssetEntry, ClientMsg, ServerMsg } from "../../site/src/server/rooms/protocol";
import { frameWithSeq } from "../../site/src/server/rooms/protocol";
import { ApiError } from "../src/sync/api";

interface Row {
  seq: number;
  bytes: Uint8Array;
  big: boolean;
}

/** The project room of site/src/server/rooms/project-room.ts, in memory. */
export class FakeServer {
  rows: Row[] = [];
  head = 0;
  base = 0;
  uploads = 0;
  signedIn = true;
  role: "owner" | "editor" | "reader" = "owner";
  readonly sockets = new Set<FakeSocket>();

  readonly transport = {
    open: (url: string) => new FakeSocket(this, url) as unknown as WebSocket,
    getUpdate: async (_: string, seq: number) => {
      const row = this.rows.find((one) => one.seq === seq);
      if (!row) throw new ApiError(404, "Not found");
      return row.bytes;
    },
    putUpdate: async (_: string, connection: string, bytes: Uint8Array, snapshotAt?: number) => {
      this.uploads++;
      const before = this.head;
      const seq = this.store(bytes, true);
      if (snapshotAt === before) {
        this.rows = this.rows.filter((row) => row.seq >= seq);
        this.base = seq;
        this.broadcast({ t: "base_moved", base: seq });
      }
      for (const socket of this.sockets)
        if (socket.connection === connection) socket.message({ t: "ack", seq });
      this.broadcast({ t: "blob", seq, size: bytes.length });
      return { seq, base: this.base };
    },
    register: async () => {
      if (!this.signedIn) throw new ApiError(401, "Not signed in.");
    },
    listProjects: async () => [{ id: "p" }],
  };

  store(bytes: Uint8Array, big: boolean) {
    this.rows.push({ seq: ++this.head, bytes: bytes.slice(), big });
    return this.head;
  }

  broadcast(message: ServerMsg | Uint8Array) {
    for (const socket of this.sockets) if (socket.greeted) socket.message(message);
  }

  lose() {
    this.rows = [];
    this.head = this.base = 0;
    this.disconnectAll();
  }

  disconnectAll(code = 1006) {
    for (const socket of [...this.sockets]) socket.hangUp(code);
  }
}

class FakeSocket {
  binaryType = "arraybuffer";
  greeted = false;
  readonly connection: string;
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: string | ArrayBuffer }) => void) | null = null;
  onclose: ((event: { code: number }) => void) | null = null;

  constructor(
    private readonly server: FakeServer,
    url: string,
  ) {
    this.connection = new URL(url).searchParams.get("_pk")!;
    setTimeout(() => {
      if (!server.signedIn) return this.hangUp(1006);
      server.sockets.add(this);
      this.onopen?.();
    }, 1);
  }

  message(message: ServerMsg | Uint8Array) {
    const data = message instanceof Uint8Array ? message.slice().buffer : JSON.stringify(message);
    setTimeout(() => this.onmessage?.({ data }), 1);
  }

  hangUp(code: number) {
    this.server.sockets.delete(this);
    this.onclose?.({ code });
  }

  close() {
    this.server.sockets.delete(this);
  }

  send(data: string | Uint8Array) {
    const { server } = this;
    if (typeof data !== "string") {
      const seq = server.store(data, false);
      this.message({ t: "ack", seq });
      server.broadcast(frameWithSeq(seq, data));
      return;
    }
    const message = JSON.parse(data) as ClientMsg;
    if (message.t === "ping") this.message({ t: "pong" });
    if (message.t !== "hello") return;
    this.greeted = true;
    const { head, base, rows, role } = server;
    let from = message.since + 1;
    if (base > 0 && message.since < base) from = base;
    if (from > head) from = 0;
    this.message({
      t: "welcome",
      version: 1,
      head,
      base,
      from,
      reset: message.since > head,
      role,
      dictionary: [],
      assets: [] as AssetEntry[],
      log_bytes: rows.reduce((sum, row) => sum + row.bytes.length, 0),
      log_count: rows.length,
    });
    if (from)
      for (const { seq, bytes, big } of rows.filter((row) => row.seq >= from))
        this.message(big ? { t: "blob", seq, size: bytes.length } : frameWithSeq(seq, bytes));
    this.message({ t: "synced", head });
  }
}
