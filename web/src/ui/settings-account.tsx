import { useCallback, useEffect, useState } from "react";
import { forgetAccount, startSession, thisDevice } from "../app/session";
import { type Account, type Device, listDevices, removeDevice, signInUrl } from "../sync/api";
import type { RoomState } from "../sync/room";
import { useProjectStore, useSnapshot, useWorkspace } from "./hooks";
import { ago, Modal } from "./kit";

export function AccountSettings() {
  const { atRisk } = useProjectStore().room;
  const unsent = useSnapshot((snapshot) => snapshot.room.unsent);
  const [account, setAccount] = useState<Account>();
  useEffect(() => {
    void startSession().then(({ account }) => setAccount(account));
  }, []);
  return (
    <>
      <section>
        <h2>Signed in</h2>
        <p>{account ? `Signed in as ${account.email} on ${location.host}.` : "Signed in."}</p>
        <p className="quiet">
          {atRisk
            ? "Some of your writing is only in this tab. Wait until it says “Synced” before you sign out."
            : unsent
              ? "Some of your writing hasn’t synced yet. It stays in this browser if you sign out, and goes up the next time you sign in here."
              : "If you sign out, projects stored in this browser stay here for the next time you sign in."}
        </p>
        <form method="POST" action="/logout" className="actions" onSubmit={forgetAccount}>
          <a href="/account" className="button">
            Manage your account
          </a>
          <button type="submit" className="button" disabled={atRisk}>
            Sign out
          </button>
        </form>
      </section>
      <Computers />
      <Sync />
    </>
  );
}

function Computers() {
  const workspace = useWorkspace();
  const [devices, setDevices] = useState<Device[] | "failed">();
  const [removing, setRemoving] = useState<Device>();
  const load = useCallback(
    () =>
      listDevices().then(setDevices, (error: unknown) => {
        console.warn("Couldn’t list the linked computers", error);
        setDevices("failed");
      }),
    [],
  );
  useEffect(() => void load(), [load]);
  return (
    <section>
      <h2>Linked computers and browsers</h2>
      {devices === undefined && <p className="quiet">Loading…</p>}
      {devices === "failed" && (
        <p>
          The list couldn’t be loaded.{" "}
          <button type="button" className="link" onClick={load}>
            Try again
          </button>
        </p>
      )}
      {Array.isArray(devices) && (
        <ul className="listing">
          {devices.map((device) => (
            <li key={device.id}>
              <span>
                {device.name}
                <small>
                  {device.id === thisDevice
                    ? "this browser"
                    : `last seen ${ago(new Date(device.lastSeenAt).getTime())}`}
                </small>
              </span>
              {device.id !== thisDevice && (
                <button type="button" className="button" onClick={() => setRemoving(device)}>
                  Remove…
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      {removing && (
        <Modal
          title={`Remove “${removing.name}” from your account?`}
          onClose={() => setRemoving(undefined)}
        >
          <p>It stops syncing until you link it again. The projects on it stay there.</p>
          <footer>
            <button
              type="button"
              className="button"
              autoFocus
              onClick={() => setRemoving(undefined)}
            >
              Keep it
            </button>
            <button
              type="button"
              className="button danger"
              onClick={() => {
                setRemoving(undefined);
                void workspace.attempt(async () => {
                  await removeDevice(removing.id);
                  await load();
                });
              }}
            >
              Remove
            </button>
          </footer>
        </Modal>
      )}
    </section>
  );
}

const SYNC: Record<RoomState["status"], string> = {
  connecting: "Connecting…",
  live: "Synced. Everything here is in your account.",
  offline: "Offline. Edits stay here and go up when the server is back.",
  "signed-out": "Not syncing, because you’ve been signed out. Edits stay in this browser.",
  "no-access": "Not syncing. You no longer have access to this project.",
  outdated: "Not syncing, because Wordy has been updated. Reload the page to carry on.",
};

function Sync() {
  const { status, role, unsent } = useSnapshot((snapshot) => snapshot.room);
  return (
    <section>
      <h2>This project</h2>
      <p>
        {status === "live" && unsent && role !== "reader" ? "Syncing…" : SYNC[status]}{" "}
        {status === "signed-out" && <a href={signInUrl()}>Sign in</a>}
      </p>
      {role === "reader" && (
        <p className="quiet">Shared with you to read. You can’t change anything in it.</p>
      )}
      {role === "editor" && <p className="quiet">Shared with you to read and write.</p>}
      {role === "owner" && (
        <p>
          <a href="/account">Share this project</a> with someone, to read it or to write in it.
        </p>
      )}
    </section>
  );
}
