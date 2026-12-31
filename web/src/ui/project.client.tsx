import { useEffect, useRef, useState } from "react";
import { useNavigate, useParams } from "react-router";
import { NotFound, openProject } from "../app/session";
import type { ProjectStore } from "../app/store";
import { type ViewId, Workspace } from "../app/workspace";
import { gate } from "../sync/api";
import { Shell } from "./shell";

const viewOf = (param: string | undefined) => (param ?? "home") as ViewId;

export function ProjectPage() {
  const { projectId, nodeId } = useParams() as { projectId: string; nodeId?: string };
  const navigate = useNavigate();
  const [workspace, setWorkspace] = useState<Workspace>();
  const [error, setError] = useState<string>();
  const latest = useRef({ navigate, nodeId });
  latest.current = { navigate, nodeId };

  useEffect(() => {
    let store: ProjectStore | undefined;
    let left = false;
    openProject(projectId).then(
      (opened) => {
        if (left) return;
        store = opened;
        store.start();
        setWorkspace(
          new Workspace(
            store,
            viewOf(latest.current.nodeId),
            (view, replace) => {
              const path = `/p/${projectId}${view === "home" ? "" : `/${view}`}`;
              void latest.current.navigate(path, { replace });
            },
            (to) => void latest.current.navigate(to === "new" ? "/#new" : "/"),
          ),
        );
      },
      (error: unknown) => {
        if (left) return;
        const way = gate(error);
        if (way) return location.assign(way);
        if (!(error instanceof NotFound)) console.error(error);
        setError(
          error instanceof NotFound
            ? "There’s no project at this address, or it isn’t shared with you."
            : "This project couldn’t be opened. Check your connection and reload the page.",
        );
      },
    );
    return () => {
      left = true;
      setWorkspace(undefined);
      setError(undefined);
      store?.close();
    };
  }, [projectId]);

  useEffect(() => {
    const view = viewOf(nodeId);
    if (workspace && workspace.state.view !== view) workspace.show(view);
  }, [workspace, nodeId]);

  if (error)
    return (
      <main className="notice">
        <p>{error}</p>
        <a href="/app">Your projects</a>
      </main>
    );
  if (!workspace) return <p className="notice">Opening your project…</p>;
  return <Shell workspace={workspace} />;
}
