import { type ComponentProps, useEffect, useId, useRef, useState } from "react";
import { GOAL_HELP, parseGoal } from "../doc/goals";

/** Saves on leaving, since a goal half typed, such as `80,`, is not one yet. */
export function GoalInput({
  goal,
  onSave,
  onDone,
  ...rest
}: {
  goal: number | undefined;
  onSave: (goal: number | undefined) => void;
  onDone?: () => void;
} & Omit<ComponentProps<"input">, "value" | "onChange">) {
  const [draft, setDraft] = useState<string>();
  const [wrong, setWrong] = useState(false);
  const help = useId();
  const cancelled = useRef(false);

  const save = () => {
    if (draft === undefined) return true;
    try {
      const next = parseGoal(draft);
      if (next !== goal) onSave(next);
      return true;
    } catch {
      return false;
    }
  };
  const latest = useRef(save);
  latest.current = save;
  useEffect(() => () => void latest.current(), []);

  return (
    <>
      <input
        {...rest}
        value={draft ?? goal ?? ""}
        aria-invalid={wrong || undefined}
        aria-describedby={wrong ? help : undefined}
        onChange={(event) => {
          setDraft(event.target.value);
          setWrong(false);
        }}
        onBlur={() => {
          const saved = cancelled.current || save();
          setWrong(!saved);
          cancelled.current = false;
          if (!saved) return;
          latest.current = () => true;
          setDraft(undefined);
          onDone?.();
        }}
        onKeyDown={(event) => {
          if (event.key !== "Enter" && event.key !== "Escape") return;
          event.preventDefault();
          event.stopPropagation();
          cancelled.current = event.key === "Escape";
          event.currentTarget.blur();
        }}
      />
      {wrong && (
        <span id={help} role="alert" className="wrong">
          {GOAL_HELP}
        </span>
      )}
    </>
  );
}
