import { Matcher } from "../doc/mentions";
import type { Project } from "../doc/project";
import type { Kind, NodeId } from "../doc/schema";
import type { Workspace } from "./workspace";

export interface NameUses {
  node: NodeId;
  kind: Kind;
  spans: { from: number; to: number; text: string }[];
}

const number = new Intl.NumberFormat("en");
const count = (many: number, one: string, more = `${one}s`) =>
  `${number.format(many)} ${many === 1 ? one : more}`;

const startsUpper = (text: string) => text.charAt(0) !== text.charAt(0).toLowerCase();

/** The new name as a use of the old one was written: “MARA”, or “the Warden” mid-sentence. */
function written(use: string, from: string, to: string): string {
  if (use !== from && use === use.toUpperCase()) return to.toUpperCase();
  const [article = ""] = /^(?:the|an?)\s/.exec(use) ?? [];
  return article && !from.startsWith(article)
    ? to.replace(/^(?:The|An?)\s/, (first) => first.toLowerCase())
    : startsUpper(use) && !startsUpper(from)
      ? to.charAt(0).toUpperCase() + to.slice(1)
      : to;
}

/** Uses of an entry's old name, `from`, that can only mean that entry. Call once it is called `to`. */
export function usesOf(project: Project, entity: NodeId, from: string, to: string): NameUses[] {
  const name = from.trim();
  const matcher = new Matcher(
    project
      .entityNames()
      .map((one) => (one.id === entity ? { ...one, names: [...one.names, name] } : one)),
  );
  return [...project.liveNodes()].flatMap((node) => {
    if (node.id === entity || !node.body) return [];
    const links: { from: number; to: number; entity: unknown }[] = [];
    let at = 0;
    for (const { insert = "", attributes } of node.body.toDelta()) {
      const end = at + insert.length;
      if (attributes?.link) links.push({ from: at, to: end, entity: attributes.link });
      at = end;
    }
    const { text } = node;
    const spans = matcher.scan(text).flatMap(({ from, to: end, candidates }) => {
      const use = text.slice(from, end);
      if (use.toLowerCase() !== name.toLowerCase()) return [];
      const linked = links.filter((link) => link.from < end && from < link.to);
      const only = linked.length
        ? linked.every((link) => link.entity === entity)
        : candidates.length === 1 && candidates[0] === entity;
      return only ? [{ from, to: end, text: written(use, name, to.trim()) }] : [];
    });
    return spans.length ? [{ node: node.id, kind: node.kind, spans }] : [];
  });
}

export function whereUsed(uses: NameUses[]): string {
  const places = uses.reduce((sum, { spans }) => sum + spans.length, 0);
  const of = (kind: Kind) => uses.filter((use) => use.kind === kind).length;
  const where = [
    of("scene") && count(of("scene"), "scene"),
    of("note") && count(of("note"), "note"),
    of("entity") && count(of("entity"), "World entry", "World entries"),
  ].filter(Boolean);
  const last = where.pop();
  const list = where.length ? `${where.join(", ")} and ${last}` : last;
  return `${count(places, "place")} in ${list}`;
}

/** Call once the new name is stored. */
export function askAfterRename(workspace: Workspace, entity: NodeId, from: string, to: string) {
  const { project } = workspace.store;
  if (project.node(entity)?.kind !== "entity" || !to.trim() || from.trim() === to.trim()) return;
  const uses = usesOf(project, entity, from, to);
  if (uses.length)
    workspace.set({
      dialog: { type: "renamed", entity, from: from.trim(), to: to.trim(), where: whereUsed(uses) },
    });
}
