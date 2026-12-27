import { createContext, useContext, useSyncExternalStore } from "react";
import { prefs } from "../app/prefs";
import type { ProjectStore, Snapshot } from "../app/store";
import type { Workspace, WorkspaceState } from "../app/workspace";

export const WorkspaceContext = createContext<Workspace | undefined>(undefined);

export function useWorkspace(): Workspace {
  const workspace = useContext(WorkspaceContext);
  if (!workspace) throw new Error("Used outside an open project");
  return workspace;
}
export const useProjectStore = (): ProjectStore => useWorkspace().store;

/** `select` must return something already held in the snapshot, not a new object. */
export function useSnapshot<T>(select: (snapshot: Snapshot) => T): T {
  const store = useProjectStore();
  return useSyncExternalStore(store.subscribe, () => select(store.snapshot));
}
export function useWorkspaceState<T>(select: (state: WorkspaceState) => T): T {
  const workspace = useWorkspace();
  return useSyncExternalStore(workspace.subscribe, () => select(workspace.state));
}
export const usePrefs = () => useSyncExternalStore(prefs.subscribe, prefs.get);
export const useCanWrite = () => useSnapshot((snapshot) => snapshot.room.role !== "reader");
