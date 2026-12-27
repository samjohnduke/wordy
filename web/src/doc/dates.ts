import type { Goals, Session } from "./project";

const DAY = 86_400_000;

/** Calendar dates are handled as UTC midnights so that clock changes can't skip or repeat a day. */
const toUtc = (date: string) => Date.parse(`${date}T00:00:00Z`);

export function localDate(at: Date = new Date()): string {
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())}`;
}
export function addDays(date: string, days: number): string {
  return new Date(toUtc(date) + days * DAY).toISOString().slice(0, 10);
}
export function daysBetween(from: string, to: string): number {
  return Math.round((toUtc(to) - toUtc(from)) / DAY);
}

export function requiredPace(goals: Goals, words: number, today: string): number | undefined {
  if (!goals.manuscript || !goals.deadline) return undefined;
  const days = daysBetween(today, goals.deadline);
  if (days < 0) return undefined;
  return Math.ceil(Math.max(goals.manuscript - words, 0) / (days + 1));
}

export function streak(sessions: Session[], today: string): number {
  const wrote = new Set(sessions.filter((day) => day.end > day.start).map((day) => day.date));
  let day = wrote.has(today) ? today : addDays(today, -1);
  let length = 0;
  for (; wrote.has(day); day = addDays(day, -1)) length++;
  return length;
}

export interface Bar {
  date: string;
  words: number;
}

export function wordsPerDay(sessions: Session[], today: string, days = 30): Bar[] {
  const words = new Map(sessions.map((day) => [day.date, Math.max(day.end - day.start, 0)]));
  return Array.from({ length: days }, (_, index) => {
    const date = addDays(today, index - days + 1);
    return { date, words: words.get(date) ?? 0 };
  });
}

export function wordsPerWeek(sessions: Session[], today: string, weeks = 26): Bar[] {
  const monday = addDays(today, -((new Date(toUtc(today)).getUTCDay() + 6) % 7));
  const bars = Array.from({ length: weeks }, (_, index) => ({
    date: addDays(monday, (index - weeks + 1) * 7),
    words: 0,
  }));
  for (const day of sessions) {
    const index = Math.floor(daysBetween(bars[0]!.date, day.date) / 7);
    if (bars[index]) bars[index].words += Math.max(day.end - day.start, 0);
  }
  return bars;
}
