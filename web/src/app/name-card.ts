import type { Project, ProjectNode } from "../doc/project";
import { type NodeId, SPACES, templateById } from "../doc/schema";

export interface Facts {
  id: NodeId;
  name: string;
  line: string;
  said: string;
  also: string;
  about: string;
  relations: { kind: string; name: string }[];
  blank: boolean;
}

const MAX_RELATIONS = 3;
const PLAIN = ["physical", "description", "appearance", "notes"];
const NOT_ABOUT = ["pronunciation", "backstory"];

const PLACING: Record<string, string[]> = {
  character: ["role", "age"],
  location: ["type", "region"],
};
const placingFields = (template: string) => PLACING[template] ?? [];

const oneLine = (text: string) => text.trim().split(/\s+/u).join(" ");

function describingField(node: ProjectNode): string {
  const template = templateById(node.template);
  const { fields } = node;
  const skipped = [...placingFields(template.id), ...NOT_ABOUT];
  const found = template.fields
    .filter(({ key }) => !skipped.includes(key) && oneLine(fields[key] ?? ""))
    .sort((a, b) => Number(b.key === "description") - Number(a.key === "description"))[0];
  if (!found) return "";
  const value = oneLine(fields[found.key]!);
  return PLAIN.includes(found.key) ? value : `${found.label}: ${value}`;
}

function placingLine(node: ProjectNode): string {
  const template = templateById(node.template);
  const { fields } = node;
  const [first, ...rest] = placingFields(template.id).map((key) => {
    const value = oneLine(fields[key] ?? "");
    return key === "age" && /^[0-9]/.test(value) ? `age ${value}` : value;
  });
  return [first || template.label, ...rest].filter(Boolean).join(" · ");
}

const isLive = (project: Project, id: NodeId) =>
  SPACES.some((space) => {
    const root = project.root(space);
    return root !== undefined && project.isWithin(id, root);
  });

/** What the card says. Follows the desktop app's `panels/card.rs`. */
export function facts(project: Project, id: NodeId): Facts | undefined {
  const node = project.node(id);
  if (node?.kind !== "entity" || !isLive(project, id)) return undefined;
  const template = templateById(node.template);
  const { fields, aliases } = node;
  const relations = node.relations
    .filter(({ to }) => isLive(project, to))
    .slice(0, MAX_RELATIONS)
    .map(({ to, kind }) => ({ kind: oneLine(kind), name: project.node(to)?.title ?? "" }));
  return {
    id,
    name: node.title,
    line: placingLine(node),
    said: template.id === "character" ? oneLine(fields.pronunciation ?? "") : "",
    also: aliases.join(", "),
    about: describingField(node),
    relations,
    blank:
      !aliases.length &&
      !relations.length &&
      template.fields.every(({ key }) => !oneLine(fields[key] ?? "")),
  };
}

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}
interface Size {
  width: number;
  height: number;
}

const GAP = 4;
const MARGIN = 8;

/** Below the name, above it when there is no room, and always inside the window. */
export function place(name: Box, card: Size, view: Size): { left: number; top: number } {
  const left = Math.max(Math.min(name.left, view.width - MARGIN - card.width), MARGIN);
  const below = name.top + name.height + GAP;
  const above = name.top - GAP - card.height;
  const lowest = view.height - MARGIN - card.height;
  if (below <= lowest) return { left, top: below };
  return { left, top: above >= MARGIN ? above : Math.max(lowest, MARGIN) };
}
