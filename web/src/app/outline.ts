import type { Project } from "../doc/project";
import type { Kind, NodeId, Space, Status } from "../doc/schema";
import { SPACES } from "../doc/schema";

export interface OutlineNode {
  id: NodeId;
  kind: Kind;
  space: Space;
  title: string;
  status: Status;
  goal: number | undefined;
  included: boolean;
  template: string | undefined;
  tags: string[];
  aliases: string[];
  parent: NodeId | undefined;
  children: NodeId[];
  trashed: boolean;
}

export interface Outline {
  nodes: ReadonlyMap<NodeId, OutlineNode>;
  roots: Partial<Record<Space, NodeId>>;
  trash: Partial<Record<Space, NodeId>>;
}

export const EMPTY_OUTLINE: Outline = { nodes: new Map(), roots: {}, trash: {} };

export function readOutline(project: Project): Outline {
  const nodes = new Map<NodeId, OutlineNode>();
  const add = (id: NodeId, trashed: boolean) => {
    const node = project.node(id);
    if (!node) return;
    const { kind, space, title, status, wordGoal, included, template, tags, aliases } = node;
    const { parent, children } = node;
    nodes.set(id, {
      id,
      kind,
      space,
      title,
      status,
      goal: wordGoal,
      included,
      template,
      tags,
      aliases,
      parent,
      children,
      trashed,
    });
    for (const child of children) add(child, trashed);
  };
  const outline: Outline = { nodes, roots: {}, trash: {} };
  for (const space of SPACES) {
    const root = project.root(space);
    const trash = project.trash(space);
    if (root) {
      outline.roots[space] = root;
      add(root, false);
    }
    if (trash) {
      outline.trash[space] = trash;
      add(trash, true);
    }
  }
  return outline;
}

export function* descend(outline: Outline, id: NodeId | undefined): Generator<OutlineNode> {
  for (const child of (id && outline.nodes.get(id)?.children) || []) {
    const node = outline.nodes.get(child);
    if (!node) continue;
    yield node;
    yield* descend(outline, child);
  }
}

export function* liveNodes(outline: Outline): Generator<OutlineNode> {
  for (const space of SPACES) yield* descend(outline, outline.roots[space]);
}

/** What stays folded once `id` can be seen. */
export function unfoldTo(
  outline: Outline,
  closed: ReadonlySet<NodeId>,
  id: NodeId,
): ReadonlySet<NodeId> {
  const next = new Set(closed);
  for (let at = outline.nodes.get(id)?.parent; at; at = outline.nodes.get(at)?.parent)
    next.delete(at);
  return next.size === closed.size ? closed : next;
}

/** The titles above a node, without its space. */
export function trail(outline: Outline, id: NodeId): string[] {
  const titles: string[] = [];
  let at = outline.nodes.get(id)?.parent;
  for (let node = at && outline.nodes.get(at); node?.parent; node = outline.nodes.get(node.parent))
    titles.unshift(node.title);
  return titles;
}

/** `#tag` filters by tag; anything else by title or alias. */
export function matchesFilter(node: OutlineNode, filter: string): boolean {
  const words = filter.toLowerCase().split(/\s+/).filter(Boolean);
  return words.every((word) =>
    word.startsWith("#")
      ? node.tags.some((tag) => tag.toLowerCase().startsWith(word.slice(1)))
      : [node.title, ...node.aliases].some((name) => name.toLowerCase().includes(word)),
  );
}
