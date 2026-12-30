import { useEffect, useSyncExternalStore } from "react";
import { MAC, withKeys } from "../app/keys";
import { thisDevice } from "../app/session";
import { prefs } from "../app/prefs";
import type { Section, Workspace } from "../app/workspace";
import { isPage } from "../app/workspace";
import type { NodeId } from "../doc/schema";
import { stepMatch } from "../editor/annotations";
import { signInUrl } from "../sync/api";
import type { RoomState } from "../sync/room";
import { Dialogs } from "./dialogs";
import { NodePane, SelectionWords, Tabs } from "./editor-pane";
import { Home } from "./home";
import { usePrefs, useSnapshot, useWorkspace, useWorkspaceState, WorkspaceContext } from "./hooks";
import { Icon, IconButton, type IconName, plural } from "./kit";
import { SidePanel } from "./panel";
import { Settings } from "./settings";
import { Sidebar } from "./sidebar";

export function Shell({ workspace }: { workspace: Workspace }) {
  useEffect(() => {
    const keys = (event: KeyboardEvent) => shortcut(workspace, event);
    window.addEventListener("keydown", keys);
    return () => window.removeEventListener("keydown", keys);
  }, [workspace]);
  useEffect(() => {
    const leaving = () => workspace.rememberPlace();
    window.addEventListener("pagehide", leaving);
    document.addEventListener("visibilitychange", leaving);
    return () => {
      window.removeEventListener("pagehide", leaving);
      document.removeEventListener("visibilitychange", leaving);
    };
  }, [workspace]);
  const { store } = workspace;
  const { ready, name, room } = useSyncExternalStore(store.subscribe, () => store.snapshot);
  useEffect(() => {
    if (name) document.title = `${name} · Wordy`;
  }, [name]);
  if (!ready) return <Waiting room={room} />;
  return (
    <WorkspaceContext value={workspace}>
      <Layout />
      <Dialogs />
    </WorkspaceContext>
  );
}

function Waiting({ room: { status, stuck } }: { room: RoomState }) {
  const text: Record<RoomState["status"], string> = {
    connecting: "Opening your project…",
    live: "Opening your project…",
    offline: "This project isn’t stored in this browser yet. It opens when you’re back online.",
    "signed-out": "You’ve been signed out.",
    "no-access": "You don’t have access to this project.",
    outdated: "Wordy has been updated. Reload the page to continue.",
  };
  return (
    <main className="notice">
      <p>
        {status === "live" && stuck
          ? "This project can’t be read in this browser yet. Nothing has been deleted. Open it in the newest Wordy on your computer."
          : text[status]}
      </p>
      {status === "signed-out" && <a href={signInUrl()}>Sign in</a>}
      <a href="/app">Your projects</a>
    </main>
  );
}

const closeDrawers = () => prefs.set({ sidebar: false, textPanel: false, worldPanel: false });

function Layout() {
  const workspace = useWorkspace();
  const { view, focus, notice } = useWorkspaceState((state) => state);
  const { sidebar, ...stored } = usePrefs();
  const panel = stored[workspace.panelPref] && !focus && !isPage(view);
  useEffect(() => {
    if (matchMedia("(max-width: 860px)").matches) closeDrawers();
  }, [view]);
  return (
    <div
      className="shell"
      data-focus={focus || undefined}
      data-sidebar={(sidebar && !focus) || undefined}
      data-panel={panel || undefined}
    >
      {!focus && <Rail />}
      {sidebar && !focus && <Sidebar />}
      <main>
        {!focus && <Tabs />}
        <Notices />
        {view === "home" ? <Home /> : view === "settings" ? <Settings /> : <NodePane id={view} />}
        <StatusBar />
      </main>
      {panel && <SidePanel />}
      <div className="scrim" onClick={closeDrawers} />
      <div className="toast" role="status">
        {notice?.text}
        {notice?.canUndo && (
          <button
            type="button"
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => workspace.undo()}
          >
            Undo
          </button>
        )}
      </div>
    </div>
  );
}

const SECTIONS: { section: Section; label: string; icon: IconName }[] = [
  { section: "manuscript", label: "Manuscript", icon: "manuscript" },
  { section: "world", label: "World", icon: "world" },
  { section: "notes", label: "Notes", icon: "notes" },
  { section: "search", label: withKeys("Search", "Mod+Shift+F"), icon: "search" },
];

function Rail() {
  const workspace = useWorkspace();
  const { view, section } = useWorkspaceState((state) => state);
  const { sidebar } = usePrefs();
  return (
    <div className="rail">
      <a href="/app" className="icon-button" title="All projects" aria-label="All projects">
        <img src="/favicon.svg" alt="" width={24} height={24} />
      </a>
      <IconButton
        icon="home"
        label={withKeys("Home", "Mod+0")}
        pressed={view === "home"}
        onClick={() => workspace.open("home")}
      />
      <div className="rail-sections" role="group" aria-label="Sidebar">
        {SECTIONS.map((one) => (
          <IconButton
            key={one.section}
            icon={one.icon}
            label={one.label}
            pressed={sidebar && section === one.section}
            onClick={() => {
              prefs.set({ sidebar: !(sidebar && section === one.section) });
              workspace.set({ section: one.section });
            }}
          />
        ))}
      </div>
      <span className="gap" />
      <IconButton
        icon="settings"
        label={withKeys("Settings", "Mod+,")}
        pressed={view === "settings"}
        onClick={() => workspace.open("settings")}
      />
    </div>
  );
}

function Notices() {
  const { status, role, unsaved, unsent, stuck } = useSnapshot((snapshot) => snapshot.room);
  const messages: React.ReactNode[] = [];
  if (status === "signed-out")
    messages.push(
      <>
        You’ve been signed out. Changes stay in this browser until you{" "}
        <a href={signInUrl()}>sign in</a>.
      </>,
    );
  if (status === "no-access")
    messages.push("You no longer have access to this project. Changes here won’t reach anyone.");
  if (status === "outdated")
    messages.push("Wordy has been updated. Reload the page to keep syncing.");
  if (unsaved)
    messages.push(
      `This browser won’t store your work (${unsaved}). Keep the tab open until it says “Synced”.`,
    );
  if (stuck)
    messages.push(
      "Some changes from another device can’t be read here yet. They have been kept, and your own writing is still saved. Open this project in the newest Wordy on your other devices and let each one sync.",
    );
  if (role === "reader" && unsent)
    messages.push(
      "You can only read this project now. Changes you made earlier are in this browser and weren’t sent.",
    );
  return messages.map((message, index) => (
    <p key={index} className="banner" role="alert">
      {message}
    </p>
  ));
}

const SYNC: Record<RoomState["status"], string> = {
  connecting: "Connecting…",
  live: "Synced",
  offline: "Offline",
  "signed-out": "Signed out",
  "no-access": "No access",
  outdated: "Reload needed",
};

function StatusBar() {
  const workspace = useWorkspace();
  const { view, focus } = useWorkspaceState((state) => state);
  const { status, role, unsent, unsaved, presence } = useSnapshot((snapshot) => snapshot.room);
  const others = new Map(
    presence
      .filter(({ device }) => device !== thisDevice)
      .map(({ device, name }) => [device, name || device]),
  );
  const words = useSnapshot((snapshot) => snapshot.words.get(view as NodeId));
  const sync =
    status === "live" && unsent && role !== "reader"
      ? "Syncing…"
      : status === "offline" && !unsaved
        ? "Offline, saved in this browser"
        : SYNC[status];
  return (
    <footer className="status">
      {words !== undefined && <span>{plural(words, "word")}</span>}
      <SelectionWords />
      <span className="gap" />
      {role === "reader" && <span>View only</span>}
      <span
        data-sync={status}
        title={others.size ? `Also here: ${[...others.values()].join(", ")}` : undefined}
      >
        {sync}
      </span>
      {focus && (
        <button type="button" onClick={() => workspace.set({ focus: false })}>
          <Icon name="close" /> Leave focus mode
        </button>
      )}
    </footer>
  );
}

const inField = (target: EventTarget | null) =>
  target instanceof HTMLElement &&
  (target.isContentEditable || target.matches("input, textarea, select"));

function shortcut(workspace: Workspace, event: KeyboardEvent) {
  // ProseMirror always claims Escape, so it arrives from the text already prevented.
  const writing = event.key === "Escape" && workspace.editor?.view.hasFocus();
  if (event.defaultPrevented && !writing) return;
  if (event.key === "Escape" && workspace.state.focus && !workspace.state.dialog)
    return workspace.set({ focus: false });
  // On a Mac, Ctrl with a letter moves the caret or deletes.
  if (!(MAC ? event.metaKey : event.ctrlKey)) return;
  const find = (mode: "find" | "replace") => () => {
    if (workspace.editor) workspace.set({ find: mode });
  };
  const step = (by: 1 | -1) => () => {
    if (workspace.editor) stepMatch(workspace.editor.view, by);
  };
  // `key` because Z is elsewhere on some keyboards. A field being typed in has its own undo.
  const letter = event.altKey ? "" : event.key.toLowerCase();
  if (letter === "z" || (letter === "y" && !event.shiftKey)) {
    if (workspace.state.dialog || inField(event.target)) return;
    event.preventDefault();
    return letter === "z" && !event.shiftKey ? workspace.undo() : workspace.redo();
  }
  // `code` because Alt changes the character that Mac keyboards produce.
  const name = `${event.altKey ? "Alt+" : ""}${event.shiftKey ? "Shift+" : ""}${event.code}`;
  const actions: Record<string, () => void> = {
    KeyP: () => workspace.set({ dialog: { type: "open" } }),
    KeyF: find("find"),
    // Cmd-H hides the browser.
    [MAC ? "Alt+KeyF" : "KeyH"]: find("replace"),
    KeyG: step(1),
    "Shift+KeyG": step(-1),
    "Shift+KeyF": () => {
      prefs.set({ sidebar: true });
      workspace.set({ section: "search", focus: false });
    },
    Digit0: () => workspace.open("home"),
    Comma: () => workspace.open("settings"),
    "Shift+KeyD": () => workspace.set({ focus: !workspace.state.focus }),
    "Shift+KeyY": () => prefs.set({ typewriter: !prefs.get().typewriter }),
    "Shift+KeyR": () => workspace.set({ dialog: { type: "reference" } }),
  };
  const action = actions[name];
  if (!action) return;
  event.preventDefault();
  if (!workspace.state.dialog) action();
}
