import { loadLoro } from "../doc/load.client";
import { newDoc, Project } from "../doc/project";
import { type Account, gate, listProjects, register, type RemoteProject } from "../sync/api";
import { type ProjectMeta, Storage } from "../sync/storage";
import { readStored, store } from "./prefs";
import { ProjectStore, wordsKey } from "./store";

const ACCOUNT_KEY = "wordy-account";

export class NotFound extends Error {}

export interface Session {
  account: Account;
  /** Undefined when this browser refuses to store anything, as some private windows do. */
  storage: Storage | undefined;
}

export let thisDevice: string | undefined;

let session: Promise<Session> | undefined;

export function startSession(): Promise<Session> {
  session ??= begin();
  session.catch(() => {
    session = undefined;
  });
  return session;
}

async function begin(): Promise<Session> {
  const [account] = await Promise.all([whoami(), loadLoro()]);
  const storage = await Storage.open(account.id).catch((error: unknown) => {
    console.warn("Can't store projects in this browser", error);
    return undefined;
  });
  return { account, storage };
}

async function whoami(): Promise<Account> {
  try {
    const account = await register();
    thisDevice = account.device;
    store(ACCOUNT_KEY, account);
    return account;
  } catch (error) {
    if (gate(error)) {
      store(ACCOUNT_KEY, null);
      throw error;
    }
    // The server can't be reached; what this person stored here is still theirs to open.
    const known = readStored<Account | null>(ACCOUNT_KEY, null);
    if (!known) throw error;
    return known;
  }
}

export const forgetAccount = () => store(ACCOUNT_KEY, null);

export interface Listed {
  id: string;
  name: string;
  role: RemoteProject["role"];
  owner: boolean;
  updatedAt?: number;
  /** The manuscript as this browser last counted it. */
  words?: number;
  local: boolean;
}

export async function projectList(): Promise<{ projects: Listed[]; offline: boolean }> {
  const { storage } = await startSession();
  const stored = new Map((await storage?.projects())?.map((meta) => [meta.id, meta]));
  let remote: RemoteProject[] | undefined;
  try {
    remote = await listProjects();
  } catch (error) {
    if (gate(error)) throw error;
    console.warn("Couldn't list projects", error);
  }
  const projects: Listed[] = (remote ?? []).map((one) => ({
    id: one.id,
    name: one.name,
    role: one.role,
    owner: one.owner,
    updatedAt: new Date(one.updatedAt).getTime(),
    local: stored.has(one.id),
  }));
  const listed = new Set(projects.map((one) => one.id));
  for (const { id, name, role, seq } of stored.values())
    if (!listed.has(id) && (!remote || seq === 0))
      projects.push({ id, name, role, owner: role === "owner", local: true });
  for (const project of projects)
    project.words = readStored<number | undefined>(wordsKey(project.id), undefined);
  return { projects, offline: !remote };
}

const blankMeta = (id: string, name: string, role: ProjectMeta["role"]): ProjectMeta => ({
  id,
  name,
  role,
  seq: 0,
  server: {},
  baseBytes: 0,
});

export async function createProject(name: string, id: string): Promise<string> {
  const { storage } = await startSession();
  if (!storage)
    throw new Error("This browser won’t store projects, so a new one can’t be started here.");
  const project = Project.create(name, id);
  await storage.create(
    blankMeta(project.id, name, "owner"),
    project.doc.export({ mode: "snapshot" }),
  );
  void navigator.storage?.persist?.();
  return project.id;
}

export async function openProject(id: string): Promise<ProjectStore> {
  const { storage } = await startSession();
  const stored = await storage?.load(id);
  if (stored?.meta) return new ProjectStore(id, stored.doc, storage, stored.meta, stored.waiting);
  // Connecting to an id nobody has used would create a project, so check that it exists first.
  const remote = (await listProjects()).find((one) => one.id === id);
  if (!remote) throw new NotFound();
  void navigator.storage?.persist?.();
  return new ProjectStore(id, newDoc(), storage, blankMeta(id, remote.name, remote.role));
}
