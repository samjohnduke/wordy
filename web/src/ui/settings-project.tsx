import { useEffect, useState } from "react";
import { type Listed, projectList } from "../app/session";
import { useCanWrite, useProjectStore, useSnapshot, useWorkspace } from "./hooks";
import { dateTime, SavedInput } from "./kit";

export function ProjectSettings() {
  const store = useProjectStore();
  const workspace = useWorkspace();
  const canWrite = useCanWrite();
  const name = useSnapshot((snapshot) => snapshot.name);
  const [projects, setProjects] = useState<Listed[] | "failed">();
  useEffect(() => {
    projectList().then(
      ({ projects }) => setProjects(projects),
      (error: unknown) => {
        console.warn("Couldn’t list projects", error);
        setProjects("failed");
      },
    );
  }, []);
  const others = Array.isArray(projects) ? projects.filter(({ id }) => id !== store.id) : [];
  return (
    <>
      <section>
        <h2>This project</h2>
        <label className="field">
          Name
          <SavedInput
            value={name}
            required
            disabled={!canWrite}
            onSave={(next) => store.renameProject(next)}
          />
        </label>
      </section>
      <section>
        <h2>Your other projects</h2>
        {projects === undefined && <p className="quiet">Loading…</p>}
        {projects === "failed" && <p className="quiet">The list couldn’t be loaded.</p>}
        {Array.isArray(projects) && !others.length && (
          <p className="quiet">This is your only project.</p>
        )}
        <ul className="listing">
          {others.map((project) => (
            <li key={project.id}>
              <span>
                {project.name || "Untitled"}
                {!project.owner && (
                  <small>
                    {project.role === "reader" ? "shared, view only" : "shared with you"}
                  </small>
                )}
              </span>
              <a className="button" href={`/app/p/${project.id}`}>
                Open
              </a>
            </li>
          ))}
        </ul>
        <div className="actions">
          <button type="button" className="button" onClick={() => workspace.leave("new")}>
            New project…
          </button>
          <button type="button" className="button" onClick={() => workspace.leave()}>
            All projects
          </button>
        </div>
      </section>
    </>
  );
}

export function UpdateSettings() {
  return (
    <section>
      <h2>Wordy on the web</h2>
      <p>Last updated {dateTime(__BUILT_AT__)}.</p>
      <p className="quiet">
        There is nothing to install here. Each time you open Wordy in a browser, you get the newest
        version. Reload the page to check now.
      </p>
      <div className="actions">
        <button type="button" className="button" onClick={() => location.reload()}>
          Check now
        </button>
        <a className="button" href="/changelog">
          What’s new
        </a>
        <a className="button" href="/download">
          Get Wordy for your computer
        </a>
      </div>
    </section>
  );
}
