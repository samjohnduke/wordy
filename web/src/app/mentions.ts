import type { Matcher, Mention } from "../doc/mentions";
import type { ProjectNode } from "../doc/project";
import { hasBody, type NodeId, SPACE_LABELS } from "../doc/schema";
import { displayTitle, itemOf, liveNodes, type Outline, type OutlineNode } from "./outline";
import type { ProjectStore } from "./store";

/** Entities found in a text, by name or by link, most mentioned first. */
export function entitiesIn(node: ProjectNode, matcher: Matcher): [NodeId, Mention[]][] {
  const found = new Map<NodeId, Mention[]>();
  const add = (id: NodeId, mention: Mention) => {
    const mentions = found.get(id);
    if (!mentions) found.set(id, [mention]);
    // A linked name is also found by its text.
    else if (!mentions.some(({ from, to }) => from < mention.to && mention.from < to))
      mentions.push(mention);
  };
  for (const mention of matcher.scan(node.text, node.id))
    if (mention.candidates.length === 1) add(mention.candidates[0]!, mention);
  let at = 0;
  for (const part of node.body?.toDelta() ?? []) {
    const from = at;
    at += part.insert?.length ?? 0;
    const link = part.attributes?.link as NodeId | undefined;
    if (link) add(link, { from, to: at, candidates: [link] });
  }
  return [...found].sort((a, b) => b[1].length - a[1].length);
}

/** The chapter around a text, or failing that its act or folder. Outside the book, the space. */
export function placeOf(outline: Outline, node: OutlineNode): string | undefined {
  if (node.space !== "manuscript") return SPACE_LABELS[node.space];
  const parent = outline.nodes.get(itemOf(outline, node).parent!);
  for (let at = parent; at; at = outline.nodes.get(at.parent!))
    if (at.kind === "chapter") return displayTitle(outline, at);
  return parent?.kind === "root" ? undefined : parent && displayTitle(outline, parent);
}

export interface Appearance {
  node: OutlineNode;
  text: string;
  mentions: Mention[];
}

/** The scenes that mention `entity`, and what they are inside. */
export function scenesNaming(store: ProjectStore, outline: Outline, entity: NodeId): Set<NodeId> {
  const shown = new Set<NodeId>();
  for (const { node } of appearances(store, outline, entity))
    if (node.space === "manuscript")
      for (let at: OutlineNode | undefined = node; at; at = outline.nodes.get(at.parent!))
        shown.add(at.id);
  return shown;
}

export function appearances(store: ProjectStore, outline: Outline, entity: NodeId): Appearance[] {
  return [...liveNodes(outline)].flatMap((node) => {
    if (node.id === entity || !hasBody(node.kind)) return [];
    const stored = store.project.node(node.id);
    if (!stored) return [];
    const hit = entitiesIn(stored, store.snapshot.matcher).find(([id]) => id === entity);
    if (!hit) return [];
    const mentions = hit[1].sort((a, b) => a.from - b.from);
    return [{ node, text: stored.text, mentions }];
  });
}
