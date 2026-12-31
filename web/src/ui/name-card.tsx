import type { EditorView } from "prosemirror-view";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { MAC } from "../app/keys";
import { type Facts, facts, place } from "../app/name-card";
import { NameHover, type Over } from "../app/name-hover";
import type { NodeId } from "../doc/schema";
import { nameBeside, nameFrom, type NameInText } from "../editor/annotations";
import { useProjectStore, useSnapshot, useWorkspace, useWorkspaceState } from "./hooks";
import { isPicture, usePicture } from "./picture";

interface Card {
  entities: NodeId[];
  name: DOMRect;
}
interface Anchored extends NameInText {
  rect: DOMRect;
}

const MODIFIERS = ["Meta", "Control", "Shift", "Alt", "CapsLock", "Fn"];

export function NameCard() {
  const workspace = useWorkspace();
  const { project } = useProjectStore();
  const view = useWorkspaceState(() => workspace.editor?.view);
  const element = useRef<HTMLDivElement>(null);
  const hover = useRef(new NameHover<Anchored>());
  const [card, setCard] = useState<Card>();

  useEffect(() => {
    if (!view) return;
    const watching = watch(view, hover.current, element, (name) =>
      setCard(
        name && {
          entities: name.entities.filter((id) => facts(project, id)),
          name: name.rect,
        },
      ),
    );
    let { doc } = view.state;
    const unsubscribe = workspace.subscribe(() => {
      if (view.state.doc === doc) return;
      doc = view.state.doc;
      watching.textMoved();
    });
    workspace.nameCard = watching.showAtCaret;
    return () => {
      workspace.nameCard = undefined;
      unsubscribe();
      watching.stop();
    };
  }, [view, workspace, project]);

  if (!card?.entities.length) return null;
  return (
    <CardBox
      key={`${card.entities.join()} ${card.name.left} ${card.name.top}`}
      card={card}
      element={element}
      onReplaced={() => hover.current.cardReplaced()}
      onKeep={(id) => {
        hover.current.dismiss();
        setCard(undefined);
        workspace.keepInView(id);
      }}
    />
  );
}

function CardBox({
  card: { entities, name },
  element,
  onReplaced,
  onKeep,
}: {
  card: Card;
  element: React.RefObject<HTMLDivElement | null>;
  onReplaced: () => void;
  onKeep: (id: NodeId) => void;
}) {
  const { project } = useProjectStore();
  useSnapshot((snapshot) => snapshot.revision);
  const focus = useWorkspaceState((state) => state.focus);
  const [chosen, setChosen] = useState(entities.length === 1 ? entities[0] : undefined);
  const found = entities.flatMap((id) => facts(project, id) ?? []);
  const shown = found.find(({ id }) => id === chosen);

  useLayoutEffect(() => {
    const { offsetWidth: width, offsetHeight: height, style } = element.current!;
    const at = place(name, { width, height }, { width: innerWidth, height: innerHeight });
    style.left = `${at.left}px`;
    style.top = `${at.top}px`;
  });

  return (
    <div
      ref={element}
      className="name-card"
      role="group"
      aria-label={shown?.name ?? "Which one?"}
      onMouseDown={(event) => event.preventDefault()}
    >
      {shown ? (
        <>
          <Details facts={shown} />
          {!focus && (
            <button type="button" className="link" tabIndex={-1} onClick={() => onKeep(shown.id)}>
              Keep open
            </button>
          )}
        </>
      ) : (
        found.map(({ id, name: title, line }) => (
          <button
            key={id}
            type="button"
            className="choice"
            tabIndex={-1}
            onClick={() => {
              onReplaced();
              setChosen(id);
            }}
          >
            <strong>{title}</strong>
            <small>{line}</small>
          </button>
        ))
      )}
    </div>
  );
}

function Details({
  facts: { id, name, line, said, also, about, relations, blank },
}: {
  facts: Facts;
}) {
  const { project } = useProjectStore();
  const portrait = usePicture(project.node(id)?.attachments.find(isPicture));
  return (
    <>
      <div className="who">
        {portrait.state !== "none" && (
          <span className="portrait">
            {portrait.state === "ready" && <img src={portrait.url} alt="" />}
          </span>
        )}
        <div>
          <strong>{name}</strong>
          <small>{line}</small>
        </div>
      </div>
      {said && <p>Say “{said}”</p>}
      {also && <p>Also called {also}</p>}
      {about && <p className="about">{about}</p>}
      {relations.length > 0 && (
        <ul>
          {relations.map((relation, index) => (
            <li key={index}>
              {relation.kind && <small>{relation.kind}</small>} {relation.name}
            </li>
          ))}
        </ul>
      )}
      {blank && <p className="quiet">No details yet</p>}
    </>
  );
}

function watch(
  view: EditorView,
  hover: NameHover<Anchored>,
  card: React.RefObject<HTMLDivElement | null>,
  onChange: (name: Anchored | undefined) => void,
) {
  let shown: Anchored | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const settle = () => {
    clearTimeout(timer);
    if (hover.deadline !== undefined)
      timer = setTimeout(
        () => {
          hover.tick(performance.now());
          settle();
        },
        Math.max(hover.deadline - performance.now(), 0),
      );
    if (hover.open !== shown) onChange((shown = hover.open));
  };
  const inCard = (event: Event) => !!card.current?.contains(event.target as Node);
  const dismiss = () => {
    hover.dismiss();
    settle();
  };
  const textMoved = () => {
    hover.textMoved();
    settle();
  };

  const over = (event: PointerEvent): Over<Anchored> => {
    if (inCard(event)) return "card";
    const target = event.target as Element | null;
    const element = target?.closest?.("[data-link], [data-entities]");
    if (!element || !view.dom.contains(element)) return undefined;
    const name = nameFrom(view.state, view.posAtDOM(element, 0));
    return name && anchored(view, name, event.clientX, event.clientY);
  };

  const pointermove = (event: PointerEvent) => {
    if (event.pointerType === "touch") return;
    const blocked = event.buttons !== 0 || view.composing;
    hover.moved({ x: event.clientX, y: event.clientY }, over(event), blocked, performance.now());
    settle();
  };
  const pointerleave = () => {
    hover.pointerLeft(performance.now());
    settle();
  };
  const pointerdown = (event: Event) => {
    if (!inCard(event)) dismiss();
  };
  const scroll = (event: Event) => {
    if ((event.target as Node).contains(view.dom)) textMoved();
  };
  const showAtCaret = () => {
    const name = nameBeside(view.state);
    if (!name) return;
    const caret = view.coordsAtPos(view.state.selection.head);
    hover.openAt(anchored(view, name, caret.left, (caret.top + caret.bottom) / 2));
    settle();
  };
  const keydown = (event: KeyboardEvent) => {
    if (MODIFIERS.includes(event.key)) return;
    const { open } = hover;
    dismiss();
    if (event.key === "Escape" && open) {
      event.preventDefault();
      // Focus mode also listens for Escape, and one press should only close the card.
      event.stopImmediatePropagation();
    }
    const command = (MAC ? event.metaKey : event.ctrlKey) && !event.shiftKey && !event.altKey;
    if (!command || event.code !== "KeyJ" || !isInText(view)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (!open) showAtCaret();
  };

  const listening = new AbortController();
  const { signal } = listening;
  document.addEventListener("pointermove", pointermove, { signal });
  document.documentElement.addEventListener("pointerleave", pointerleave, { signal });
  document.addEventListener("pointerdown", pointerdown, { signal, capture: true });
  document.addEventListener("scroll", scroll, { signal, capture: true });
  document.addEventListener("compositionstart", dismiss, { signal });
  window.addEventListener("keydown", keydown, { signal, capture: true });
  window.addEventListener("blur", dismiss, { signal });
  window.addEventListener("resize", textMoved, { signal });

  return {
    textMoved,
    showAtCaret,
    stop() {
      listening.abort();
      textMoved();
    },
  };
}

/** A read-only text never has the focus, but it can still hold the selection. */
const isInText = (view: EditorView) =>
  view.hasFocus() ||
  (!view.editable && !document.activeElement?.closest("input, textarea, select, dialog"));

/** The row of a wrapped name that is at the point. */
function anchored(view: EditorView, name: NameInText, x: number, y: number): Anchored {
  const range = document.createRange();
  const [start, end] = [view.domAtPos(name.from, 1), view.domAtPos(name.to, -1)];
  range.setStart(start.node, start.offset);
  range.setEnd(end.node, end.offset);
  const rows = [...range.getClientRects()].filter(({ width }) => width > 0);
  const row =
    rows.find((one) => one.left <= x && x <= one.right && one.top <= y && y <= one.bottom) ??
    rows.find((one) => one.top <= y && y <= one.bottom) ??
    rows.at(-1);
  return { ...name, rect: row ?? range.getBoundingClientRect() };
}
