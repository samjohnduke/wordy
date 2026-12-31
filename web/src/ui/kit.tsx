import {
  type ComponentProps,
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";

const ICONS = {
  home: "M3 11.5 12 4l9 7.5M5.5 9.5V20h13V9.5M10 20v-6h4v6",
  manuscript: "M5 4h11l3 3v13H5zM8.5 9h7M8.5 12.5h7M8.5 16h4.5",
  world: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18",
  notes: "M5 4h14v11l-5 5H5zM14 20v-5h5M8.5 8.5h7M8.5 12h4",
  search: "M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13M15.5 15.5 20 20",
  sun: "M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8M12 2.5v2.5M12 19v2.5M2.5 12H5M19 12h2.5M5.3 5.3 7 7M17 17l1.7 1.7M5.3 18.7 7 17M17 7l1.7-1.7",
  moon: "M19.5 14.5A8 8 0 0 1 9.5 4.5a8 8 0 1 0 10 10",
  picture: "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M15.5 8.5h.01",
  settings: "M4 7h9M17 7h3M4 17h3M11 17h9M15 4.5v5M9 14.5v5",
  plus: "M12 5v14M5 12h14",
  close: "M6 6l12 12M18 6 6 18",
  more: "M5 12h.01M12 12h.01M19 12h.01",
  chevron: "M9 6l6 6-6 6",
  link: "M10 14a4 4 0 0 0 6 .5l3-3a4 4 0 0 0-6-6l-1 1M14 10a4 4 0 0 0-6-.5l-3 3a4 4 0 0 0 6 6l1-1",
  comment: "M4 5h16v11H11l-4 4v-4H4z",
  panel: "M4 5h16v14H4zM15 5v14",
  sidebar: "M4 5h16v14H4zM9 5v14",
  break: "M4 12h3M10.5 12h3M17 12h3",
  highlight: "M5 20h14M8 16l-1-3 8-9 4 4-9 8z",
  up: "M6 15l6-6 6 6",
  down: "M6 9l6 6 6-6",
  back: "M15 6l-6 6 6 6",
  focus: "M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5M9 12h6",
  person: "M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2M12 3a4 4 0 1 0 0 8 4 4 0 0 0 0-8",
  place:
    "M20 10c0 5-5.5 10.2-7.4 11.8a1 1 0 0 1-1.2 0C9.5 20.2 4 15 4 10a8 8 0 0 1 16 0M12 7a3 3 0 1 0 0 6 3 3 0 0 0 0-6",
  culture: "M3 7l9-5 9 5zM6 18v-7M10 18v-7M14 18v-7M18 18v-7M3 22h18",
  system:
    "M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16M12 10a2 2 0 1 0 0 4 2 2 0 0 0 0-4M12 2v2M12 20v2M2 12h2M14 12h8M7 3.3l4 7M17 3.3l-1 1.8M20.7 7l-1.8 1M20.7 17l-1.8-1M17 20.7l-1-1.8M7 20.7l4-7M3.3 17l1.8-1M3.3 7l1.8 1",
  object:
    "M11 21.7a2 2 0 0 0 2 0l7-4a2 2 0 0 0 1-1.7V8a2 2 0 0 0-1-1.7l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.7zM12 22V12M3.3 7l8.7 5 8.7-5M7.5 4.3l9 5.1",
  other: "M12 3l4.5 7h-9zM3 14h7v7H3zM17.5 14a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7",
  clear: "M7 5h12M13 5l-1.5 6M10 15l-1 4M4 4l16 16",
} as const;
export type IconName = keyof typeof ICONS;

/** By template id, with the same pictures as the desktop app. */
export const ENTITY_ICONS: Record<string, IconName> = {
  character: "person",
  location: "place",
  culture: "culture",
  system: "system",
  object: "object",
  custom: "other",
};

export const Icon = ({ name }: { name: IconName }) => (
  <svg viewBox="0 0 24 24" className="icon" aria-hidden="true">
    <path d={ICONS[name]} />
  </svg>
);

export function IconButton({
  icon,
  label,
  pressed,
  ...rest
}: { icon: IconName; label: string; pressed?: boolean } & ComponentProps<"button">) {
  return (
    <button
      type="button"
      className="icon-button"
      aria-label={label}
      title={label}
      aria-pressed={pressed}
      {...rest}
    >
      <Icon name={icon} />
    </button>
  );
}

export interface MenuItem {
  label: string;
  run: () => void;
  checked?: boolean;
  danger?: boolean;
  disabled?: boolean;
}

const MARGIN = 8;

export function Menu({
  label,
  items,
  children,
  className = "icon-button",
}: {
  label: string;
  items: (MenuItem | "divider")[] | (() => (MenuItem | "divider")[]);
  children: ReactNode;
  className?: string;
}) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const id = useId();

  useLayoutEffect(() => {
    if (!open || !button.current || !menu.current) return;
    const at = button.current.getBoundingClientRect();
    const { offsetWidth: width, offsetHeight: height, style } = menu.current;
    style.left = `${Math.max(MARGIN, Math.min(at.left, innerWidth - width - MARGIN))}px`;
    const below = at.bottom + 4;
    style.top = `${below + height > innerHeight - MARGIN ? Math.max(MARGIN, at.top - height - 4) : below}px`;
    menu.current.querySelector<HTMLElement>("button:enabled")?.focus();
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const outside = (event: Event) => {
      const target = event.target as globalThis.Node;
      if (!menu.current?.contains(target) && !button.current?.contains(target)) setOpen(false);
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("scroll", outside, true);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("scroll", outside, true);
    };
  }, [open]);

  const close = () => {
    setOpen(false);
    button.current?.focus();
  };
  const move = (event: KeyboardEvent) => {
    if (event.key === "Escape" || event.key === "Tab") {
      event.preventDefault();
      event.stopPropagation();
      return close();
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const buttons = [...menu.current!.querySelectorAll<HTMLElement>("button:enabled")];
    const at = buttons.indexOf(document.activeElement as HTMLElement);
    const next = at + (event.key === "ArrowDown" ? 1 : -1);
    buttons[(next + buttons.length) % buttons.length]?.focus();
  };

  return (
    <>
      <button
        ref={button}
        type="button"
        className={className}
        aria-label={label}
        title={label}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onClick={(event) => {
          event.stopPropagation();
          setOpen(!open);
        }}
      >
        {children}
      </button>
      {open && (
        <div ref={menu} id={id} role="menu" aria-label={label} className="menu" onKeyDown={move}>
          {(typeof items === "function" ? items() : items).map((item, index) =>
            item === "divider" ? (
              <hr key={index} />
            ) : (
              <button
                key={index}
                type="button"
                role={item.checked === undefined ? "menuitem" : "menuitemradio"}
                aria-checked={item.checked}
                className={item.danger ? "danger" : undefined}
                disabled={item.disabled}
                onClick={(event) => {
                  event.stopPropagation();
                  close();
                  item.run();
                }}
              >
                {item.label}
              </button>
            ),
          )}
        </div>
      )}
    </>
  );
}

export function Modal({
  title,
  onClose,
  children,
  bare = false,
}: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  bare?: boolean;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    dialog.current?.showModal();
    return () => before?.focus();
  }, []);
  return (
    <dialog
      ref={dialog}
      className={bare ? "palette" : "modal"}
      aria-label={title}
      onClose={onClose}
      onClick={(event) => {
        if (event.target === dialog.current) onClose();
      }}
    >
      <div>
        {!bare && <h2>{title}</h2>}
        {children}
      </div>
    </dialog>
  );
}

type Field = HTMLInputElement | HTMLTextAreaElement;
const SAVE_AFTER_MS = 600;

/** An input that saves shortly after typing stops, and doesn't fight the typist over remote changes. */
export function SavedInput({
  value,
  onSave,
  onDone,
  onEnter,
  multiline = false,
  wraps = false,
  required = false,
  ...rest
}: {
  value: string;
  onSave: (value: string) => void;
  /** After leaving the field: the text it had on entering and the text it has now. */
  onDone?: (before: string, after: string) => void;
  onEnter?: () => void;
  multiline?: boolean;
  /** One line of text, shown on as many lines as it needs. */
  wraps?: boolean;
} & Omit<ComponentProps<"input">, "value" | "onChange">) {
  const [draft, setDraft] = useState<string | undefined>();
  const entered = useRef(value);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const save = (text: string) => {
    clearTimeout(timer.current);
    timer.current = undefined;
    if ((text.trim() || !required) && text !== value) onSave(text);
  };
  const undo = () => {
    clearTimeout(timer.current);
    timer.current = undefined;
    if (value !== entered.current) onSave(entered.current);
    setDraft(undefined);
  };
  const latest = useRef(() => {});
  latest.current = () => {
    if (timer.current !== undefined && draft !== undefined) save(draft);
  };
  useEffect(() => () => latest.current(), []);

  const area = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    if (!wraps || !area.current || CSS.supports("field-sizing", "content")) return;
    area.current.style.height = "auto";
    area.current.style.height = `${area.current.scrollHeight}px`;
  });

  const shared = {
    ...rest,
    value: draft ?? value,
    onFocus: () => {
      entered.current = value;
    },
    onChange: ({ target }: { target: Field }) => {
      const text = wraps ? target.value.replace(/\s*\n\s*/g, " ") : target.value;
      setDraft(text);
      clearTimeout(timer.current);
      timer.current = undefined;
      // A title emptied to type another isn't unnamed yet.
      if (wraps && !text.trim()) return;
      timer.current = setTimeout(() => save(text), SAVE_AFTER_MS);
    },
    onBlur: () => {
      if (draft === undefined) return;
      const text = draft.trim() || !required ? draft : value;
      save(text);
      setDraft(undefined);
      if (text !== entered.current) onDone?.(entered.current, text);
    },
    onKeyDown: (event: KeyboardEvent<Field>) => {
      if (event.key === "Escape" && !multiline) {
        const field = event.currentTarget;
        if (draft !== undefined) {
          event.stopPropagation();
          flushSync(undo);
        }
        field.blur();
        return;
      }
      if (event.key !== "Enter" || multiline || event.nativeEvent.isComposing) return;
      // `onDone` may open a dialog, and this keypress would go on to press its button.
      event.preventDefault();
      event.currentTarget.blur();
      onEnter?.();
    },
  };
  return multiline || wraps ? (
    <textarea
      {...(shared as unknown as ComponentProps<"textarea">)}
      ref={area}
      rows={wraps ? 1 : undefined}
    />
  ) : (
    <input {...(shared as unknown as ComponentProps<"input">)} />
  );
}

const CLOTHS = 6;
/** The colour a project is bound in. The account page on the site picks the same one. */
export const clothFor = (id: string) =>
  [...id].reduce((sum, character) => sum + character.charCodeAt(0), 0) % CLOTHS;

export const number = new Intl.NumberFormat();
export const plural = (count: number, one: string, many = `${one}s`) =>
  `${number.format(count)} ${count === 1 ? one : many}`;
const moment = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
export const dateTime = (at: number) => moment.format(at);

const DAY_MS = 86_400_000;
const relative = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });
const longDate = new Intl.DateTimeFormat(undefined, { dateStyle: "medium" });
export function ago(at: number) {
  const days = Math.round(
    (new Date().setHours(0, 0, 0, 0) - new Date(at).setHours(0, 0, 0, 0)) / DAY_MS,
  );
  return days < 7 ? relative.format(-days, "day") : longDate.format(at);
}
