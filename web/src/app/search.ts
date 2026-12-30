import type { Project } from "../doc/project";
import { hasBody } from "../doc/schema";
import { liveItems, openedBy, type Outline, type OutlineNode } from "./outline";

export interface Found {
  node: OutlineNode;
  body: string;
  hits: RegExpExecArray[];
  /** The other names and sheet fields that match, a line at a time. */
  details: { text: string; hit: RegExpExecArray }[];
}

/** `pattern` must be global. */
export function searchProject(outline: Outline, project: Project, pattern: RegExp): Found[] {
  const first = (text: string) => text.matchAll(pattern).next().value;
  return [...liveItems(outline)].flatMap((node) => {
    const stored = project.node(openedBy(outline, node.id));
    const body = stored && hasBody(stored.kind) ? stored.text : "";
    const hits = [...body.matchAll(pattern)];
    const details = [...node.aliases, ...Object.values(stored?.fields ?? {})]
      .flatMap((value) => value.split("\n"))
      .flatMap((text) => {
        const hit = first(text);
        return hit ? [{ text, hit }] : [];
      });
    return hits.length || details.length || first(node.title)
      ? [{ node, body, hits, details }]
      : [];
  });
}
