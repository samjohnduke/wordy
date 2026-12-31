import type { Role } from "./storage";

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

export interface Account {
  /** This browser, as the server knows it. */
  device: string;
  id: string;
  email: string;
  name: string;
}
export interface RemoteProject {
  id: string;
  name: string;
  role: Role;
  owner: boolean;
  updatedAt: string | number;
}

async function call(path: string, init?: RequestInit): Promise<Response> {
  const response = await fetch(path, { credentials: "same-origin", ...init });
  if (response.ok) return response;
  const body = (await response.json().catch(() => null)) as { error?: string } | null;
  throw new ApiError(response.status, body?.error ?? `The server answered ${response.status}`);
}

const project = (id: string) => `/api/projects/${encodeURIComponent(id)}`;

function browserName(): string {
  const { userAgent } = navigator;
  const browser = /Edg\//.test(userAgent)
    ? "Edge"
    : /Firefox\//.test(userAgent)
      ? "Firefox"
      : /Chrome\//.test(userAgent)
        ? "Chrome"
        : /Safari\//.test(userAgent)
          ? "Safari"
          : "Browser";
  return `Wordy on the web (${browser})`;
}

/** The server only opens rooms for registered devices; this browser is one. */
export async function register(): Promise<Account> {
  const response = await call("/api/devices", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ name: browserName(), platform: "web", appVersion: "web" }),
  });
  const { user, device } = (await response.json()) as { user: Account; device: { id: string } };
  return { ...user, device: device.id };
}

export interface Device {
  id: string;
  name: string;
  platform: string;
  lastSeenAt: string | number;
}

export async function listDevices(): Promise<Device[]> {
  const response = await call("/api/devices");
  return ((await response.json()) as { devices: Device[] }).devices;
}

export async function removeDevice(id: string): Promise<void> {
  await call(`/api/devices/${encodeURIComponent(id)}`, { method: "DELETE" });
}

export async function listProjects(): Promise<RemoteProject[]> {
  const response = await call("/api/projects");
  return ((await response.json()) as { projects: RemoteProject[] }).projects;
}

export async function getUpdate(id: string, seq: number): Promise<Uint8Array> {
  const response = await call(`${project(id)}/updates/${seq}`);
  return new Uint8Array(await response.arrayBuffer());
}

export async function putUpdate(
  id: string,
  connection: string,
  bytes: Uint8Array,
  snapshotAt?: number,
): Promise<{ seq: number; base: number }> {
  const response = await call(`${project(id)}/updates`, {
    method: "PUT",
    headers: {
      "x-wordy-connection": connection,
      ...(snapshotAt === undefined ? {} : { "x-wordy-snapshot-at": String(snapshotAt) }),
    },
    body: bytes as BufferSource,
  });
  return response.json();
}

export async function getAsset(id: string, sha256: string): Promise<ArrayBuffer> {
  return (await call(`${project(id)}/assets/${sha256}`)).arrayBuffer();
}

export async function putAsset(id: string, sha256: string, bytes: ArrayBuffer): Promise<void> {
  await call(`${project(id)}/assets/${sha256}`, { method: "PUT", body: bytes });
}

export const signInUrl = () =>
  `/login?callbackURL=${encodeURIComponent(location.pathname + location.search)}`;

/** Where to send someone the site won't let in yet, or undefined if `error` isn't about that. */
export function gate(error: unknown): string | undefined {
  if (!(error instanceof ApiError)) return undefined;
  if (error.status === 401) return signInUrl();
  // On the routes the app starts with, the site only refuses accounts that have no passkey.
  if (error.status === 403) return `/account/passkey?next=${encodeURIComponent(location.pathname)}`;
  return undefined;
}
