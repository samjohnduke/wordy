export const GOAL_HELP = "Not saved. Type a whole number, such as 80,000 or 80k.";

/** `80000`, `80,000`, `80 000` or `80k`. Empty or zero means no goal; throws when it makes no sense. */
export function parseGoal(text: string): number | undefined {
  const typed = text.trim();
  if (!typed) return undefined;
  const thousands = /k$/i.test(typed);
  const count = thousands ? typed.slice(0, -1).trimEnd() : typed;
  const separator = /[,\s]/.exec(count)?.[0];
  const [first = "", ...rest] = separator ? count.split(separator) : [count];
  const grouped =
    !separator || (first.length >= 1 && first.length <= 3 && rest.every((one) => one.length === 3));
  const digits = first + rest.join("");
  const goal = Number(digits) * (thousands ? 1000 : 1);
  if (!grouped || !/^[0-9]+$/.test(digits) || !Number.isSafeInteger(goal))
    throw new Error(GOAL_HELP);
  return goal || undefined;
}
