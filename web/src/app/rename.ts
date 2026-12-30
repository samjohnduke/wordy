import { Matcher } from "../doc/mentions";
import type { Project } from "../doc/project";
import type { NodeId } from "../doc/schema";
import type { Workspace } from "./workspace";

export interface RenameAnswer {
  label: string;
  replace: boolean;
  recognise: boolean;
}
export interface RenameOffer {
  message: string;
  detail: string;
  /** The first is the suggested one, and the last changes nothing. */
  answers: RenameAnswer[];
}

const number = new Intl.NumberFormat("en");
const count = (many: number, one: string) =>
  `${number.format(many)} ${one}${many === 1 ? "" : "s"}`;
const answer = (label: string, does: { replace?: true; recognise?: true } = {}): RenameAnswer => ({
  label,
  replace: false,
  recognise: false,
  ...does,
});

/** Follows the desktop app's `rename_offer`. */
export function renameOffer(
  from: string,
  to: string,
  linked: number,
  scenes: number,
  unlinked: number,
): RenameOffer | undefined {
  const mentions = count(linked, "linked mention");
  const places = count(scenes, "scene");
  const uses = count(unlinked, "unlinked use");
  if (linked && unlinked)
    return {
      message: `“${from}” is still in the text. Update it for “${to}”?`,
      detail:
        `Replacing changes ${mentions} in ${places} to “${to}”. ` +
        `Recognising adds “${from}” as another name, for ${uses}, and changes no text.`,
      answers: [
        answer("Replace and recognise", { replace: true, recognise: true }),
        answer("Only replace", { replace: true }),
        answer("Only recognise", { recognise: true }),
        answer("Leave as is"),
      ],
    };
  if (linked)
    return {
      message: `Also replace ${mentions} in the text?`,
      detail: `“${from}” becomes “${to}” under its links, in ${places}.`,
      answers: [answer("Replace", { replace: true }), answer("Keep text")],
    };
  if (unlinked)
    return {
      message: `Also recognise “${from}” as “${to}”?`,
      detail: `The text still has ${uses} of “${from}”. This adds it as another name and changes no text.`,
      answers: [answer("Recognise", { recognise: true }), answer("Not now")],
    };
  return undefined;
}

/** Unlinked uses that would be `entity`'s alone if `name` were one of its names, and are not now. */
export function usesMissedWithout(project: Project, entity: NodeId, name: string): number {
  const names = project.entityNames();
  const now = new Matcher(names);
  const then = new Matcher(
    names.map((one) => (one.id === entity ? { ...one, names: [...one.names, name] } : one)),
  );
  let missed = 0;
  for (const node of project.liveNodes()) {
    if (node.id === entity || !node.body) continue;
    const links: { from: number; to: number }[] = [];
    let at = 0;
    for (const { insert = "", attributes } of node.body.toDelta()) {
      if (attributes?.link) links.push({ from: at, to: at + insert.length });
      at += insert.length;
    }
    const found = (matcher: Matcher) =>
      matcher
        .scan(node.text, node.id)
        .filter(
          ({ from, to, candidates }) =>
            candidates.length === 1 &&
            candidates[0] === entity &&
            !links.some((link) => link.from < to && from < link.to),
        ).length;
    missed += Math.max(found(then) - found(now), 0);
  }
  return missed;
}

/** Call once the new name is stored. */
export function askAfterRename(workspace: Workspace, entity: NodeId, from: string, to: string) {
  const { project } = workspace.store;
  if (project.node(entity)?.kind !== "entity" || !from.trim() || !to.trim()) return;
  const linked = project.linkedMentions(entity, from);
  // A comma would make one other name into two on the desktop.
  const unlinked = from.includes(",") ? 0 : usesMissedWithout(project, entity, from);
  const total = linked.reduce((sum, one) => sum + one.count, 0);
  const offer = renameOffer(from, to, total, linked.length, unlinked);
  if (offer) workspace.set({ dialog: { type: "renamed", entity, from, to, offer } });
}
