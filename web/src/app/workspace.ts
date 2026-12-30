import type { NodeId, Space } from "../doc/schema";
import type { Editor } from "../editor/view";
import { prefs, readStored, store } from "./prefs";
import type { RenameOffer } from "./rename";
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
  | { type: "renamed"; entity: NodeId; from: string; to: string; offer: RenameOffer }
  | { type: "delete"; node: NodeId };

export interface Place {
  from: number;
  to: number;
}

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
  /** Where the caret and scroll were in each text, for coming back to it. */
  readonly places = new Map<NodeId, Place & { scroll: number }>();
  private jump: { node: NodeId; place: Place } | undefined;
  private unnamed: NodeId | undefined;
  private readonly listeners = new Set<() => void>();
  private noticeTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    readonly store: ProjectStore,
    view: ViewId,
    private readonly navigate: (view: ViewId) => void,
  ) {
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

  /** Follows the address bar. */
  show(view: ViewId) {
    if (isPage(view)) return this.set({ view, find: "closed" });
    const node = this.store.snapshot.outline.nodes.get(view);
    const tabs = this.state.tabs.includes(view) ? this.state.tabs : [...this.state.tabs, view];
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
  }

  open(view: ViewId, place?: Place) {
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
    const { tabs, view } = this.state;
    const index = tabs.indexOf(id);
    const rest = tabs.filter((tab) => tab !== id);
    store(this.tabsKey, rest);
    this.set({ tabs: rest });
    if (view === id) this.navigate(rest[Math.min(index, rest.length - 1)] ?? "home");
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

  keepInView(reference: NodeId) {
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
