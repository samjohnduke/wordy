import {
  isContainer,
  type Kind,
  KIND_LABELS,
  type NodeId,
  type Space,
  templateById,
} from "../doc/schema";
import type { OutlineNode } from "./outline";
import type { Workspace } from "./workspace";

const RANK: Partial<Record<Kind, number>> = { root: 0, act: 1, chapter: 2, scene: 3 };
const USUAL: Record<Space, Kind> = { manuscript: "chapter", world: "entity", notes: "note" };

export const canHold = (parent: OutlineNode, kind: Kind) =>
  isContainer(parent.kind) && (RANK[kind] === undefined || RANK[parent.kind]! < RANK[kind]!);

/** Adds beside or inside what is open, at the nearest level that suits the new item. */
export function createItem(
  workspace: Workspace,
  space: Space = workspace.space,
  kind: Kind = USUAL[space],
  template?: string,
) {
  const { project, snapshot } = workspace.store;
  const { nodes, roots } = snapshot.outline;
  const root = roots[space];
  if (!root) return;
  let parent = nodes.get(workspace.state.view as NodeId);
  if (parent?.space !== space || parent.trashed) parent = nodes.get(root)!;
  let after: NodeId | undefined;
  while (!canHold(parent, kind) && parent.parent) {
    after = parent.id;
    parent = nodes.get(parent.parent)!;
  }
  if (kind === "scene") return workspace.addScene(parent.id, after);
  if (kind === "chapter") return workspace.addChapter(parent.id, after);
  const label = template ? templateById(template).label : KIND_LABELS[kind];
  const title = template === "custom" ? "New item" : `New ${label.toLowerCase()}`;
  const id = project.createNode(parent.id, kind, title, after);
  if (template) project.edit(id, (node) => node.set("template", template));
  workspace.added(id);
  workspace.openNew(id);
}
