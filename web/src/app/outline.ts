import type { Project } from "../doc/project";
import type { Kind, NodeId, Space } from "../doc/schema";
import { SPACES } from "../doc/schema";

export interface OutlineNode {
  id: NodeId;
  kind: Kind;
  space: Space;
  title: string;
  included: boolean;
  template: string | undefined;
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
    const { kind, space, title, included, template, aliases, parent, children } = node;
    nodes.set(id, {
      id,
      kind,
      space,
      title,
      included,
      template,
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

const UNTITLED: Partial<Record<Kind, string>> = {
  scene: "Untitled scene",
  chapter: "Untitled chapter",
};

/** The one scene of a chapter that acts as a page: unnamed, and not left out of the book. */
function pageScene(outline: Outline, chapter: OutlineNode): OutlineNode | undefined {
  if (chapter.kind !== "chapter" || chapter.children.length !== 1) return undefined;
  const scene = outline.nodes.get(chapter.children[0]!);
  return scene?.kind === "scene" && !scene.title.trim() && scene.included ? scene : undefined;
}

export const isPageChapter = (outline: Outline, node: OutlineNode) =>
  pageScene(outline, node) !== undefined;

/** What opens for `id`: the text of a page, never its chapter. */
export function openedBy(outline: Outline, id: NodeId): NodeId {
  const node = outline.nodes.get(id);
  return (node && pageScene(outline, node)?.id) ?? id;
}

/** What the author sees and acts on for `node`: the chapter of a page, never its scene. */
export function itemOf(outline: Outline, node: OutlineNode): OutlineNode {
  const parent = outline.nodes.get(node.parent!);
  return parent && pageScene(outline, parent)?.id === node.id ? parent : node;
}

/** Live nodes as the author sees them, with each page once, as its chapter. */
export function* liveItems(outline: Outline): Generator<OutlineNode> {
  for (const node of liveNodes(outline)) if (itemOf(outline, node) === node) yield node;
}

/** Whether a number can stand in for the title of `node`. */
export const canBeUntitled = (outline: Outline, node: OutlineNode) =>
  node.kind === "scene" && outline.nodes.get(node.parent!)?.kind === "chapter";

export function displayTitle(outline: Outline, node: OutlineNode): string {
  const item = itemOf(outline, node);
  if (item.title.trim()) return item.title;
  if (!canBeUntitled(outline, item)) return UNTITLED[item.kind] ?? "Untitled";
  const { children } = outline.nodes.get(item.parent!)!;
  const scenes = children.filter((child) => outline.nodes.get(child)?.kind === "scene");
  return `Scene ${scenes.indexOf(item.id) + 1}`;
}

/** For lists that don't show the chapter, where “Scene 2” alone could be in any of them. */
export function fullTitle(outline: Outline, node: OutlineNode): string {
  const item = itemOf(outline, node);
  const title = displayTitle(outline, item);
  if (item.title.trim() || !canBeUntitled(outline, item)) return title;
  return `${title} of ${displayTitle(outline, outline.nodes.get(item.parent!)!)}`;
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

/** The titles above an item, without its space. */
export function trail(outline: Outline, id: NodeId): string[] {
  const titles: string[] = [];
  const from = outline.nodes.get(id);
  const at = from && itemOf(outline, from).parent;
  for (let node = at && outline.nodes.get(at); node?.parent; node = outline.nodes.get(node.parent))
    titles.unshift(displayTitle(outline, node));
  return titles;
}
