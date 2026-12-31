import { type FormEvent, type ReactNode, useCallback, useEffect, useState } from "react";
import { useNavigate } from "react-router";
import { ulid } from "ulid";
import { createProject, type Listed, projectList } from "../app/session";
import { gate } from "../sync/api";
import { ago, clothFor, plural } from "./kit";

export function Projects() {
  const [list, setList] = useState<{ projects: Listed[]; offline: boolean }>();
  const [error, setError] = useState<string>();

  const load = useCallback(() => {
    setError(undefined);
    projectList().then(setList, (error: unknown) => {
      const way = gate(error);
      if (way) return location.assign(way);
      console.error(error);
      setError("Your projects couldn’t be loaded. Check your connection and try again.");
    });
  }, []);
  useEffect(load, [load]);

  const first = list?.projects.length === 0;
  return (
    <div className="library">
      <div className="binding cloth">
        <header className="masthead">
          <a href="/" className="brand">
            <img src="/favicon.svg" alt="" width={28} height={28} />
            Wordy
          </a>
          <a href="/account">Account</a>
        </header>
        {list && !first && <h1>Your projects</h1>}
      </div>
      <main className="projects">
        {error && (
          <p className="banner" role="alert">
            {error}{" "}
            <button type="button" onClick={load}>
              Try again
            </button>
          </p>
        )}
        {list?.offline && (
          <p className="banner">
            The server can’t be reached, so only projects stored in this browser are shown.
          </p>
        )}
        {!list && !error && <p className="quiet">Loading…</p>}
        {list && first && (
          <section className="welcome">
            <NewBook onError={setError}>
              <h1>What are you writing?</h1>
              <p>Give it a working title. You can change it whenever you like.</p>
            </NewBook>
            <p className="quiet">
              Already writing in the desktop app? Turn on sync there and your project appears here.
            </p>
          </section>
        )}
        {list && !first && (
          <ul className="shelf">
            {list.projects.map((project) => (
              <li key={project.id}>
                <Book project={project} />
              </li>
            ))}
            <li>
              <NewBook onError={setError} />
            </li>
          </ul>
        )}
      </main>
    </div>
  );
}

function Book({ project }: { project: Listed }) {
  const navigate = useNavigate();
  const { id, name, owner, role, updatedAt, words } = project;
  return (
    <a
      className="book"
      href={`/app/p/${id}`}
      onClick={(event) => {
        if (event.metaKey || event.ctrlKey || event.shiftKey) return;
        event.preventDefault();
        void navigate(`/p/${id}`);
      }}
    >
      <span className="cover cloth" data-cloth={clothFor(id)}>
        <strong>{name || "Untitled"}</strong>
        {!owner && <span>{role === "reader" ? "Shared, view only" : "Shared with you"}</span>}
      </span>
      {words !== undefined && <span className="count">{plural(words, "word")}</span>}
      <small>{updatedAt ? `Edited ${ago(updatedAt)}` : "Only in this browser so far"}</small>
    </a>
  );
}

function NewBook({
  onError,
  children,
}: {
  onError: (message: string) => void;
  children?: ReactNode;
}) {
  const navigate = useNavigate();
  // Chosen up front so that the cover shown here is the one the project keeps.
  const [id] = useState(() => ulid());
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const create = async (event: FormEvent) => {
    event.preventDefault();
    if (!name.trim() || busy) return;
    setBusy(true);
    try {
      void navigate(`/p/${await createProject(name.trim(), id)}`);
    } catch (error) {
      onError(error instanceof Error ? error.message : String(error));
      setBusy(false);
    }
  };
  const bound = children !== undefined || name.trim() !== "";
  return (
    <div className="book-new">
      <span
        className={bound ? "cover cloth" : "cover unbound"}
        data-cloth={clothFor(id)}
        aria-hidden="true"
      >
        <strong>{name.trim() || (children ? "Untitled" : "Start another")}</strong>
      </span>
      <form onSubmit={create}>
        {children}
        <input
          value={name}
          autoFocus={location.hash === "#new"}
          required
          placeholder="Working title"
          aria-label="Name of a new project"
          onChange={(event) => setName(event.target.value.normalize("NFC"))}
        />
        <button type="submit" className="button primary" disabled={busy}>
          Create project
        </button>
      </form>
    </div>
  );
}
