import type { NodeId } from "../doc/schema";
import { addCommentMark, markableRange } from "../editor/commands";
import { schema } from "../editor/schema";
import type { Workspace } from "./workspace";

export function startComment(workspace: Workspace) {
  const view = workspace.editor?.view;
  if (!view) return;
  if (!markableRange(view.state)) return workspace.notify("Select the words to comment on.");
  const id = workspace.store.project.addComment(workspace.state.view as NodeId, "");
  addCommentMark(id)(view.state, view.dispatch);
  workspace.showPanel("comments");
  workspace.set({ comment: { id, editing: true } });
}

export function editComment(workspace: Workspace) {
  const { $from } = workspace.editor!.view.state.selection;
  const mark = $from.marks().find((one) => one.type === schema.marks.comment);
  if (!mark) return startComment(workspace);
  workspace.showPanel("comments");
  workspace.set({ comment: { id: mark.attrs.value, editing: true } });
}
