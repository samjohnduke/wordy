import type { Matcher, Mention } from "../doc/mentions";
import type { ProjectNode } from "../doc/project";
import { hasBody, type NodeId } from "../doc/schema";
import { liveNodes, type Outline, type OutlineNode } from "./outline";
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

export interface Appearance {
  node: OutlineNode;
  text: string;
  mentions: Mention[];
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
