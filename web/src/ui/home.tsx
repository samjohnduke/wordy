import { useEffect, useMemo, useState } from "react";
import { descend, liveNodes, type OutlineNode } from "../app/outline";
import { type Bar, daysBetween, localDate, requiredPace, streak, wordsPerDay } from "../doc/dates";
import { scanPlaceholders } from "../doc/placeholders";
import type { Goals } from "../doc/project";
import { hasBody, type NodeId, STATUS_LABELS } from "../doc/schema";
import { useCanWrite, useProjectStore, useSnapshot, useWorkspace } from "./hooks";
import { clothFor, number, plural, Ring, SavedInput } from "./kit";
import { GoalInput } from "./goal-input";
import { createItem, totalWords } from "./sidebar";

const dayFormat = new Intl.DateTimeFormat(undefined, {
  day: "numeric",
  month: "short",
  timeZone: "UTC",
});
const day = (date: string) => dayFormat.format(new Date(`${date}T00:00:00Z`));

function useToday() {
  const [today, setToday] = useState(localDate);
  useEffect(() => {
    const timer = setInterval(() => setToday(localDate()), 30_000);
    return () => clearInterval(timer);
  }, []);
  return today;
}

export function Home() {
  const store = useProjectStore();
  const canWrite = useCanWrite();
  const today = useToday();
  useEffect(() => store.flushSession(), [store]);
  const name = useSnapshot((snapshot) => snapshot.name);
  const goals = useSnapshot((snapshot) => snapshot.goals);
  const sessions = useSnapshot((snapshot) => snapshot.sessions);
  const total = useSnapshot((snapshot) => snapshot.manuscriptWords);
  const session = sessions.find((one) => one.date === today);
  const written = store.writtenToday(today);
  const live = useMemo(
    () =>
      session && total !== undefined
        ? sessions.map((one) => (one === session ? { ...one, end: total } : one))
        : sessions,
    [sessions, session, total],
  );
  const pace = total === undefined ? undefined : requiredPace(goals, total, today);
  const run = streak(live, today);
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const started = [...descend(outline, outline.roots.manuscript)].length > 0;
  const daysWritten = live.filter((one) => one.end > one.start).length;
  return (
    <div className="page-scroll home">
      <div className="binding cloth" data-cloth={clothFor(store.id)}>
        <SavedInput
          className="title"
          aria-label="Project name"
          value={name}
          required
          readOnly={!canWrite}
          onSave={(next) => store.renameProject(next)}
        />
        {!started && canWrite && <FirstScene />}
        {started && <Continue />}
      </div>
      <div className="overview">
        {(started || live.length > 0) && (
          <dl className="stats">
            <Progress label="Today" words={written} goal={goals.daily} />
            <Progress label="Manuscript" words={total} goal={goals.manuscript} />
            <div>
              <dt>Streak</dt>
              <dd>{number.format(run)}</dd>
              <small>{run === 1 ? "day" : "days"} in a row</small>
              <span className="week" aria-hidden="true">
                {wordsPerDay(live, today, 7).map((one) => (
                  <i
                    key={one.date}
                    data-wrote={one.words > 0 || undefined}
                    title={`${day(one.date)}: ${plural(one.words, "word")}`}
                  />
                ))}
              </span>
            </div>
            {pace !== undefined && goals.deadline && (
              <div>
                <dt>To finish by {day(goals.deadline)}</dt>
                <dd>{number.format(pace)}</dd>
                <small>
                  words a day for {plural(daysBetween(today, goals.deadline) + 1, "day")}
                </small>
              </div>
            )}
          </dl>
        )}
        {canWrite && started && <GoalFields goals={goals} />}
        {daysWritten > 1 && (
          <div className="charts">
            <Bars title="Words per day" bars={wordsPerDay(live, today)} describe={day} />
          </div>
        )}
        {started && <Placeholders />}
        <Chapters />
      </div>
    </div>
  );
}

function Progress({
  label,
  words,
  goal,
}: {
  label: string;
  words: number | undefined;
  goal: number | undefined;
}) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>{words === undefined ? "…" : number.format(words)}</dd>
      <small>{goal ? `of ${number.format(goal)} words` : "words"}</small>
      {!!goal && <Ring value={words ?? 0} goal={goal} />}
    </div>
  );
}

function FirstScene() {
  const workspace = useWorkspace();
  return (
    <section className="lead">
      <h2>Write your first scene</h2>
      <p>Your book starts here, with Chapter 1 and a blank scene.</p>
      <div className="actions">
        <button type="button" className="button primary" onClick={() => workspace.startWriting()}>
          Start writing
        </button>
        <button
          type="button"
          className="button"
          onClick={() => createItem(workspace, "manuscript", "chapter")}
        >
          Plan a chapter
        </button>
        <button
          type="button"
          className="button"
          onClick={() => createItem(workspace, "world", "entity", "character")}
        >
          Add a character
        </button>
      </div>
    </section>
  );
}

const EXCERPT_LENGTH = 220;

function Continue() {
  const store = useProjectStore();
  const workspace = useWorkspace();
  const canWrite = useCanWrite();
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const scenes = [...descend(outline, outline.roots.manuscript)].filter(
    (node) => node.kind === "scene",
  );
  const scene = scenes.find((node) => node.id === workspace.lastText) ?? scenes[0];
  if (!scene) return null;
  const parent = outline.nodes.get(scene.parent!);
  const text = (store.project.node(scene.id)?.text ?? "").replace(/(?:\*{3}|\s)+/g, " ").trim();
  return (
    <section className="lead">
      {parent && parent.kind !== "root" && <p className="quiet">{parent.title}</p>}
      <h2>{scene.title}</h2>
      {text && (
        <p className="excerpt">
          {text.length > EXCERPT_LENGTH
            ? `…${text.slice(-EXCERPT_LENGTH).replace(/^\S*\s/, "")}`
            : text}
        </p>
      )}
      <div className="actions">
        <button type="button" className="button primary" onClick={() => workspace.open(scene.id)}>
          {!canWrite ? "Read" : text ? "Continue writing" : "Start writing"}
        </button>
      </div>
    </section>
  );
}

function GoalFields({ goals }: { goals: Goals }) {
  const { project } = useProjectStore();
  return (
    <details className="goals">
      <summary>
        {goals.daily || goals.manuscript || goals.deadline ? "Change your goals" : "Set a goal"}
      </summary>
      <label>
        Words a day
        <GoalInput
          goal={goals.daily}
          placeholder="e.g. 500"
          onSave={(daily) => project.setGoals({ ...project.goals, daily })}
        />
      </label>
      <label>
        Manuscript length
        <GoalInput
          goal={goals.manuscript}
          placeholder="e.g. 80,000"
          onSave={(manuscript) => project.setGoals({ ...project.goals, manuscript })}
        />
      </label>
      <label>
        Deadline
        <input
          type="date"
          value={goals.deadline ?? ""}
          onChange={(event) =>
            project.setGoals({ ...goals, deadline: event.target.value || undefined })
          }
        />
      </label>
    </details>
  );
}

const CHART = { height: 120, gap: 2 };

function Bars({
  title,
  bars,
  describe,
}: {
  title: string;
  bars: Bar[];
  describe: (date: string) => string;
}) {
  const [active, setActive] = useState<number>();
  const most = Math.max(...bars.map((bar) => bar.words));
  const shown = active === undefined ? undefined : bars[active];
  return (
    <figure className="chart">
      <figcaption>
        {title}
        <output>
          {shown ? (
            <>
              <strong>{number.format(shown.words)}</strong> {describe(shown.date)}
            </>
          ) : (
            most > 0 && `Best: ${number.format(most)}`
          )}
        </output>
      </figcaption>
      <div
        className="bars"
        style={{ height: CHART.height, gap: CHART.gap }}
        onPointerLeave={() => setActive(undefined)}
      >
        {bars.map((bar, index) => (
          <span
            key={bar.date}
            data-active={index === active || undefined}
            onPointerEnter={() => setActive(index)}
          >
            <i
              style={{
                height: bar.words ? `max(3px, ${(bar.words / most) * 100}%)` : 0,
              }}
            />
          </span>
        ))}
      </div>
      <div className="axis">
        <span>{day(bars[0]!.date)}</span>
        <span>{day(bars.at(-1)!.date)}</span>
      </div>
      <details>
        <summary>As a table</summary>
        <table>
          <tbody>
            {bars
              .filter((bar) => bar.words)
              .map((bar) => (
                <tr key={bar.date}>
                  <td>{describe(bar.date)}</td>
                  <td>{number.format(bar.words)}</td>
                </tr>
              ))}
          </tbody>
        </table>
      </details>
    </figure>
  );
}

function Placeholders() {
  const store = useProjectStore();
  const workspace = useWorkspace();
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const words = useSnapshot((snapshot) => snapshot.words);
  const found = useMemo(
    () =>
      [...liveNodes(outline)].flatMap((node) =>
        hasBody(node.kind)
          ? scanPlaceholders(store.project.node(node.id)?.text ?? "").map((marker) => ({
              node,
              ...marker,
            }))
          : [],
      ),
    // `words` changes whenever text does.
    [store, outline, words],
  );
  return (
    <section>
      <h2>Left to fill in</h2>
      {found.length === 0 && (
        <p className="quiet">
          Write TK or [a note] where something is missing and it shows up here.
        </p>
      )}
      <ul className="links">
        {found.map(({ node, offset, marker, snippet }) => (
          <li key={`${node.id}-${offset}`}>
            <button
              type="button"
              onClick={() => workspace.open(node.id, { from: offset, to: offset + marker.length })}
            >
              {node.title}
              <q>{snippet}</q>
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}

const MOST_PERCENT = 999;

function ChapterGoal({ node: { id, goal }, words }: { node: OutlineNode; words: number }) {
  const { project } = useProjectStore();
  const canWrite = useCanWrite();
  const [editing, setEditing] = useState(false);
  const progress =
    goal &&
    `${Math.min(Math.floor((words * 100) / goal), MOST_PERCENT)}% of ${number.format(goal)}`;
  if (!canWrite) return progress || null;
  if (editing)
    return (
      <GoalInput
        autoFocus
        goal={goal}
        placeholder="e.g. 5,000"
        aria-label="Word goal for this chapter"
        onSave={(next) => project.setWordGoal(id, next)}
        onDone={() => setEditing(false)}
      />
    );
  return (
    <button
      type="button"
      className="link"
      title="Word goal for this chapter"
      onClick={() => setEditing(true)}
    >
      {progress || "Set goal"}
    </button>
  );
}

function Chapters() {
  const workspace = useWorkspace();
  const outline = useSnapshot((snapshot) => snapshot.outline);
  const words = useSnapshot((snapshot) => snapshot.words);
  const rows = [...descend(outline, outline.roots.manuscript)].filter(
    (node) => node.kind === "chapter" || (node.kind === "scene" && isTop(node.parent)),
  );
  function isTop(parent: NodeId | undefined) {
    return outline.nodes.get(parent!)?.kind !== "chapter";
  }
  if (!rows.length) return null;
  return (
    <section>
      <h2>Chapters</h2>
      <table>
        <thead>
          <tr>
            <th>Title</th>
            <th>Status</th>
            <th>Scenes</th>
            <th>Words</th>
            <th>Goal</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((node) => (
            <tr key={node.id} data-out={!node.included || undefined}>
              <td>
                <button type="button" className="link" onClick={() => workspace.open(node.id)}>
                  {node.title}
                </button>
              </td>
              <td>{STATUS_LABELS[node.status]}</td>
              <td>
                {node.kind === "scene"
                  ? "–"
                  : [...descend(outline, node.id)].filter((one) => one.kind === "scene").length}
              </td>
              <td>{number.format(totalWords(outline, words, node.id))}</td>
              <td>
                {node.kind === "chapter" && (
                  <ChapterGoal node={node} words={totalWords(outline, words, node.id)} />
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}
