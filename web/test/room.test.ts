import "fake-indexeddb/auto";
import type { LoroDoc } from "loro-crdt";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { newDoc } from "../src/doc/project";
import { Room, type RoomState } from "../src/sync/room";
import { Storage } from "../src/sync/storage";
import { FakeServer } from "./server";

let server: FakeServer;
let rooms: Room[] = [];
let account = 0;

beforeAll(() => {
  vi.stubGlobal("location", { protocol: "https:", host: "wordy.test" });
  vi.spyOn(Math, "random").mockReturnValue(0);
});
beforeEach(() => {
  server = new FakeServer();
  account++;
});
afterEach(() => {
  for (const room of rooms) room.close();
  rooms = [];
});

async function open(browser: string) {
  const storage = await Storage.open(`${browser}-${account}`);
  const { doc, meta } = await storage.load("p");
  const states: RoomState[] = [];
  const room = new Room(
    "p",
    doc,
    storage,
    meta,
    () => "Novel",
    (state) => states.push(state),
    server.transport,
  );
  rooms.push(room);
  room.connect();
  return { doc, room, storage, states };
}

const write = (doc: LoroDoc, text: string) => {
  doc.getText("t").insert(doc.getText("t").length, text);
  doc.commit();
};
const read = (doc: LoroDoc) => doc.getText("t").toString();
const until = (check: () => unknown) =>
  vi.waitFor(() => expect(check()).toBeTruthy(), { timeout: 5_000, interval: 10 });
const settled = (...open: { room: Room }[]) =>
  until(() => open.every(({ room }) => room.online && !room.state.unsent && room["saving"] === 0));

test("edits reach the other browser, both ways", async () => {
  const [a, b] = [await open("a"), await open("b")];
  await settled(a, b);
  write(a.doc, "from a");
  await until(() => read(b.doc) === "from a");
  write(b.doc, ", from b");
  await until(() => read(a.doc) === "from a, from b");
  await settled(a, b);
});

test("a push sends only what the room lacks", async () => {
  const a = await open("a");
  await settled(a);
  write(a.doc, "long opening ".repeat(500));
  await settled(a);
  write(a.doc, "x");
  await settled(a);
  expect(server.rows).toHaveLength(2);
  expect(server.rows[1]!.bytes.length).toBeLessThan(400);
});

test("edits made offline survive a reload and are sent later", async () => {
  const a = await open("a");
  await settled(a);
  server.signedIn = false;
  server.disconnectAll();
  write(a.doc, "written offline");
  await until(() => !a.room.atRisk);
  a.room.close();
  server.signedIn = true;
  const again = await open("a");
  expect(read(again.doc)).toBe("written offline");
  expect(again.room.state.unsent).toBe(true);
  await settled(again);
  const b = await open("b");
  await until(() => read(b.doc) === "written offline");
});

test("leaving is only a risk until the room or this browser has the words", async () => {
  const a = await open("a");
  await settled(a);
  let finish = () => {};
  const slow = new Promise<void>((resolve) => {
    finish = resolve;
  });
  vi.spyOn(a.storage, "append").mockReturnValue(slow);
  write(a.doc, "typed");
  expect(a.room.atRisk).toBe(true);
  await until(() => !a.room.atRisk);
  expect(server.rows).toHaveLength(1);
  expect(a.room["saving"]).toBeGreaterThan(0);
  finish();
});

test("a reload asks only for what is new", async () => {
  const [a, b] = [await open("a"), await open("b")];
  await settled(a, b);
  write(a.doc, "one");
  await until(() => read(b.doc) === "one");
  await settled(a, b);
  b.room.close();
  const again = await open("b");
  expect(read(again.doc)).toBe("one");
  await settled(again);
  expect(server.head).toBe(1);
});

test("large updates go over HTTP and are fetched by others", async () => {
  const [a, b] = [await open("a"), await open("b")];
  await settled(a, b);
  let state = 1;
  const noise = Array.from({ length: 700_000 }, () => {
    state = Math.imul(state, 1103515245) + 12345;
    return String.fromCharCode(33 + ((state >>> 16) % 90));
  }).join("");
  write(a.doc, noise);
  await until(() => read(b.doc) === noise);
  await settled(a);
  expect(server.uploads).toBe(1);
});

test("a room that lost its history is refilled, keeping what others put there since", async () => {
  const [a, b] = [await open("a"), await open("b")];
  await settled(a, b);
  for (const word of ["one ", "two ", "three "]) {
    write(a.doc, word);
    await settled(a);
  }
  await until(() => read(b.doc) === "one two three ");
  await settled(b);
  b.room.close();
  server.lose();
  await settled(a);
  await until(() => server.head > 0);
  const again = await open("b");
  write(again.doc, "four");
  await settled(again);
  await until(() => read(a.doc) === "one two three four");
  const fresh = await open("c");
  await until(() => read(fresh.doc) === "one two three four");
});

test("a long log is replaced by one snapshot", async () => {
  const seed = newDoc();
  let from = seed.version();
  for (let i = 0; i < 520; i++) {
    write(seed, "a");
    server.store(seed.export({ mode: "update", from }), false);
    from = seed.version();
  }
  const a = await open("a");
  await until(() => server.rows.length === 1);
  await settled(a);
  expect(server.base).toBe(521);
  const b = await open("b");
  await until(() => read(b.doc).length === 520);
  expect(server.uploads).toBe(1);
});

test("readers never send, and a promoted reader does", async () => {
  server.role = "reader";
  const a = await open("a");
  await until(() => a.room.online);
  write(a.doc, "not allowed");
  await new Promise((resolve) => setTimeout(resolve, 400));
  expect(server.head).toBe(0);
  server.broadcast({ t: "role", role: "editor" });
  await settled(a);
  expect(server.head).toBe(1);
});

test("being signed out stops retrying", async () => {
  server.signedIn = false;
  const a = await open("a");
  await until(() => a.room.state.status === "signed-out");
});

test("losing access stops retrying", async () => {
  const a = await open("a");
  await settled(a);
  server.disconnectAll(4403);
  expect(a.room.state.status).toBe("no-access");
});

test("remote edits wait while text is being composed", async () => {
  const [a, b] = [await open("a"), await open("b")];
  await settled(a, b);
  b.room.hold();
  write(a.doc, "later");
  await settled(a);
  await new Promise((resolve) => setTimeout(resolve, 50));
  expect(read(b.doc)).toBe("");
  b.room.release();
  await until(() => read(b.doc) === "later");
});

test("a second tab's additions survive the first tab tidying its storage", async () => {
  const storage = await Storage.open(`tidy-${account}`);
  const { doc } = await storage.load("p");
  const sent: Uint8Array[] = [];
  doc.subscribeLocalUpdates((bytes) => sent.push(bytes));
  for (let i = 0; i < 70; i++) write(doc, "a");
  for (const bytes of sent) await storage.append("p", bytes);
  const [first, second] = await Promise.all([storage.load("p"), storage.load("p")]);
  expect([read(first.doc).length, read(second.doc).length]).toEqual([70, 70]);
  await storage.append("p", second.doc.export({ mode: "update", from: first.doc.version() }));
  expect(read((await storage.load("p")).doc)).toHaveLength(70);
});
