import type { NodeId, Space } from "../doc/schema";
import type { Editor } from "../editor/view";
import { descend, openedBy, type Outline } from "./outline";
import { type Place, Places } from "./places";
import { prefs, readStored, store } from "./prefs";
import type { ProjectStore } from "./store";

export type Page = "home" | "settings";
export type ViewId = Page | NodeId;
export type Panel = "sheet" | "comments" | "versions";
export type Section = Space | "search";

export type Dialog =
  | { type: "open" }
  | { type: "link"; range?: { from: number; to: number } }
  | { type: "reference" }
  | { type: "which"; entities: NodeId[] }
  | { type: "renamed"; entity: NodeId; from: string; to: string; where: string }
  | { type: "delete"; node: NodeId };

export interface WorkspaceState {
  view: ViewId;
  tabs: NodeId[];
  section: Section;
  panel: Panel;
  dialog: Dialog | undefined;
  find: "closed" | "find" | "replace";
  focus: boolean;
  reference: NodeId | undefined;
  /** Whether the sheet tab shows what is open rather than `reference`. */
  ownSheet: boolean;
  /** The comment being looked at, and whether its text is being written. */
  comment: { id: string; editing: boolean } | undefined;
  notice: string | undefined;
  /** Changes whenever the open editor's text or selection does. */
  editorTick: number;
}

export const isPage = (view: string): view is Page => view === "home" || view === "settings";

/** What is open where. The document itself is in `ProjectStore`. */
export class Workspace {
  state: WorkspaceState;
  editor: Editor | undefined;
  readonly places: Places;
  /** The item the sidebar last unfolded to. */
  revealed: ViewId | undefined;
  /** Where the last move leads. The address bar, and so `state.view`, follows a moment later. */
  heading: ViewId;
  private jump: { node: NodeId; place: Place } | undefined;
  private unnamed: NodeId | undefined;
  private settled: Outline | undefined;
  private readonly listeners = new Set<() => void>();
  private noticeTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    readonly store: ProjectStore,
    view: ViewId,
    private readonly visit: (view: ViewId, replace?: boolean) => void,
  ) {
    this.heading = view;
    this.places = new Places(`wordy-places-${store.id}`);
    this.state = {
      view,
      tabs: readStored<NodeId[]>(this.tabsKey, []),
      section: "manuscript",
      panel: "sheet",
      dialog: undefined,
      find: "closed",
      focus: false,
      reference: undefined,
      ownSheet: false,
      comment: undefined,
      notice: undefined,
      editorTick: 0,
    };
    this.show(view);
    store.subscribe(() => this.settle());
  }
  /** Text opens with room to write; the world is mostly read from its sheets. */
  get panelPref(): "textPanel" | "worldPanel" {
    const { view } = this.state;
    const node = isPage(view) ? undefined : this.store.snapshot.outline.nodes.get(view);
    return node?.space === "world" ? "worldPanel" : "textPanel";
  }
  private get lastTextKey() {
    return `wordy-last-${this.store.id}`;
  }
  get lastText(): NodeId | undefined {
    return readStored<NodeId | undefined>(this.lastTextKey, undefined);
  }
  private get tabsKey() {
    return `wordy-tabs-${this.store.id}`;
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };
  set(change: Partial<WorkspaceState>) {
    this.state = { ...this.state, ...change };
    for (const listener of [...this.listeners]) listener();
  }

  private opened(id: NodeId): NodeId {
    return openedBy(this.store.snapshot.outline, id);
  }

  /** A chapter can become a page at any time, here or on another device. */
  private settle() {
    const { outline } = this.store.snapshot;
    if (outline === this.settled) return;
    this.settled = outline;
    const { view, tabs, reference } = this.state;
    if (reference && this.opened(reference) !== reference)
      this.set({ reference: this.opened(reference) });
    if (!isPage(view) && this.opened(view) !== view) return this.show(view);
    if (tabs.some((tab) => this.opened(tab) !== tab)) {
      const settled = [...new Set(tabs.map((tab) => this.opened(tab)))];
      store(this.tabsKey, settled);
      this.set({ tabs: settled });
    }
  }

  private navigate(view: ViewId, replace?: boolean) {
    this.heading = view;
    this.visit(view, replace);
  }

  /** Follows the address bar. */
  show(asked: ViewId) {
    this.heading = asked;
    if (isPage(asked)) return this.set({ view: asked, find: "closed" });
    const view = this.opened(asked);
    const node = this.store.snapshot.outline.nodes.get(view);
    const tabs = [...new Set([...this.state.tabs.map((tab) => this.opened(tab)), view])];
    store(this.tabsKey, tabs);
    if (node?.kind === "scene") store(this.lastTextKey, view);
    this.set({
      view,
      tabs,
      find: "closed",
      comment: undefined,
      ownSheet: node?.kind === "entity",
      ...(node && this.state.section !== "search" ? { section: node.space } : {}),
    });
    if (view !== asked) this.navigate(view, true);
  }

  open(asked: ViewId, place?: Place) {
    const view = isPage(asked) ? asked : this.opened(asked);
    if (place && !isPage(view)) {
      if (view === this.state.view && this.editor) {
        this.editor.select(place.from, place.to);
        this.editor.view.focus();
        return;
      }
      this.jump = { node: view, place };
    }
    if (view !== this.state.view) this.navigate(view);
  }

  openNew(node: NodeId) {
    this.unnamed = node;
    this.open(node);
  }

  /** True once for a node just created here, whose name is still a stand-in. */
  takeUnnamed(node: NodeId): boolean {
    if (this.unnamed !== node) return false;
    this.unnamed = undefined;
    return true;
  }

  takeJump(node: NodeId): Place | undefined {
    const { jump } = this;
    if (jump?.node !== node) return undefined;
    this.jump = undefined;
    return jump.place;
  }

  closeTab(id: NodeId) {
    this.closeTabs((tab) => tab === id);
  }
  private closeTabs(closes: (tab: NodeId) => boolean) {
    const { nodes } = this.store.snapshot.outline;
    const { tabs, view } = this.state;
    const rest = tabs.filter((tab) => !closes(tab));
    store(this.tabsKey, rest);
    this.set({ tabs: rest });
    if (isPage(view) || !closes(view)) return;
    const stays = (tab: NodeId) => !closes(tab) && nodes.has(tab);
    const at = tabs.indexOf(view);
    this.navigate(tabs.slice(at).find(stays) ?? tabs.slice(0, at).findLast(stays) ?? "home");
  }

  trash(id: NodeId) {
    const { project } = this.store;
    this.closeTabs((tab) => project.isWithin(tab, id));
    project.trashNode(id);
  }
  deleteForever(id: NodeId) {
    const { project } = this.store;
    this.closeTabs((tab) => project.isWithin(tab, id));
    project.deleteNode(id);
  }

  startWriting() {
    const { snapshot } = this.store;
    const root = snapshot.outline.roots.manuscript;
    if (!root) return;
    const items = [...descend(snapshot.outline, root)];
    const empty = items.find((node) => node.kind === "chapter" && !node.children.length);
    if (empty) this.addScene(empty.id);
    else this.open(this.store.project.createChapter(root, "New chapter"));
  }
  addChapter(parent: NodeId, after?: NodeId) {
    this.openNew(this.store.project.createChapter(parent, "New chapter", after));
  }
  addScene(chapter: NodeId) {
    this.open(this.store.project.createNode(chapter, "scene", ""));
  }

  /** The open text notes its own place on closing, which leaving the page doesn't do. */
  rememberPlace() {
    const { editor } = this;
    const { view } = this.state;
    const scroller = editor?.view.dom.closest(".page-scroll");
    if (!editor || !scroller || isPage(view)) return;
    this.places.set(view, { ...editor.selection(), scroll: scroller.scrollTop });
  }

  attachEditor(editor: Editor | undefined) {
    this.editor = editor;
    this.set({ editorTick: this.state.editorTick + 1 });
  }
  editorChanged() {
    this.set({ editorTick: this.state.editorTick + 1 });
  }

  showPanel(panel: Panel) {
    prefs.set({ [this.panelPref]: true });
    this.set({ panel, focus: false });
  }

  keepInView(asked: NodeId) {
    const reference = this.opened(asked);
    this.showPanel("sheet");
    this.set({ reference, ownSheet: false });
  }

  notify(notice: string) {
    clearTimeout(this.noticeTimer);
    this.set({ notice });
    this.noticeTimer = setTimeout(() => this.set({ notice: undefined }), 4_000);
  }

  /** Runs a change that may fail and says so if it does. */
  attempt = async (work: () => unknown) => {
    try {
      await work();
    } catch (error) {
      console.error(error);
      this.notify(error instanceof Error ? error.message : String(error));
    }
  };
}
