import type { Spot } from "../doc/project";
import { hasBody, type NodeId, type Space } from "../doc/schema";
import type { Editor } from "../editor/view";
import { Arranging, type Step } from "./arranging";
import { descend, fullTitle, openedBy, type Outline, type OutlineNode } from "./outline";
import { type Place, Places } from "./places";
import { prefs, readStored, store } from "./prefs";
import { askAfterRename } from "./rename";
import type { ProjectStore } from "./store";

export type Page = "home" | "settings";
export type ViewId = Page | NodeId;
export type Panel = "sheet" | "comments" | "versions";
export type Section = Space | "search";
export type SettingsSection =
  "account" | "export" | "appearance" | "text" | "project" | "shortcuts" | "updates" | "advanced";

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
  settings: SettingsSection;
  /** Whose scenes the manuscript is narrowed to. */
  mentions: NodeId | undefined;
  resolvedShown: boolean;
  panel: Panel;
  dialog: Dialog | undefined;
  find: "closed" | "find" | "replace";
  focus: boolean;
  reference: NodeId | undefined;
  /** Whether the sheet tab shows what is open rather than `reference`. */
  ownSheet: boolean;
  /** The comment being looked at, and whether its text is being written. */
  comment: { id: string; editing: boolean } | undefined;
  notice: { text: string; canUndo: boolean } | undefined;
  /** Changes whenever the open editor's text or selection does. */
  editorTick: number;
}

export const isPage = (view: string): view is Page => view === "home" || view === "settings";

/** What is open where. The document itself is in `ProjectStore`. */
export class Workspace {
  state: WorkspaceState;
  editor: Editor | undefined;
  readonly places: Places;
  readonly arranging = new Arranging();
  /** The item the sidebar last unfolded to. */
  revealed: ViewId | undefined;
  /** Where the last move leads. The address bar, and so `state.view`, follows a moment later. */
  heading: ViewId;
  private beforeSettings: ViewId = "home";
  /** Set while a page with names in it is open. */
  nameCard: (() => void) | undefined;
  private jump: { node: NodeId; place: Place } | undefined;
  private unnamed: NodeId | undefined;
  private settled: Outline | undefined;
  private readonly listeners = new Set<() => void>();
  private noticeTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    readonly store: ProjectStore,
    view: ViewId,
    private readonly visit: (view: ViewId, replace?: boolean) => void,
    /** Goes to the list of projects. */
    readonly leave: (to?: "new") => void = () => {},
  ) {
    this.heading = view;
    this.places = new Places(`wordy-places-${store.id}`);
    this.state = {
      view,
      tabs: readStored<NodeId[]>(this.tabsKey, []),
      section: "manuscript",
      settings: "account",
      mentions: undefined,
      resolvedShown: false,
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
    if (asked === "settings" && this.state.view !== "settings")
      this.beforeSettings = this.state.view;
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
      if (view === this.state.view && view === this.heading && this.editor) {
        this.editor.select(place.from, place.to);
        this.editor.view.focus();
        return;
      }
      this.jump = { node: view, place };
    }
    if (view === this.heading) return;
    this.navigate(view);
    // Turning back before the address bar has moved changes no address, so nothing else shows it.
    if (view === this.state.view) this.show(view);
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

  closeOpenTab() {
    const { view } = this.state;
    if (!isPage(view)) this.closeTab(view);
  }
  stepTab(by: 1 | -1) {
    const { view } = this.state;
    const { nodes } = this.store.snapshot.outline;
    const tabs = this.state.tabs.filter((tab) => nodes.has(tab));
    if (!tabs.length) return;
    const at = isPage(view) ? (by > 0 ? -1 : 0) : tabs.indexOf(view);
    this.open(tabs[(at + by + tabs.length) % tabs.length]!);
  }

  /** The part of the project being worked in. */
  get space(): Space {
    const { view, section } = this.state;
    const open = isPage(view) ? undefined : this.store.snapshot.outline.nodes.get(view);
    return open?.space ?? (section === "search" ? "manuscript" : section);
  }
  /** Goes to the page above or below the open one in the sidebar. */
  stepPage(by: 1 | -1) {
    const { outline } = this.store.snapshot;
    const readable = (node: OutlineNode) => hasBody(node.kind);
    const pages = [...descend(outline, outline.roots[this.space])].filter(readable);
    const at = pages.findIndex((node) => node.id === this.state.view);
    const next = at < 0 ? pages.at(by > 0 ? 0 : -1) : pages[at + by];
    if (next) this.open(next.id);
  }

  showSection(section: Section) {
    this.leaveSettings();
    prefs.set({ sidebar: true });
    this.set({ section, focus: false, mentions: undefined });
  }
  showMentions(mentions: NodeId) {
    this.showSection("manuscript");
    this.set({ mentions });
  }
  focusSidebar() {
    this.showSection(this.space);
    setTimeout(() => {
      const rows = document.querySelectorAll<HTMLElement>(".tree [role=treeitem]");
      ([...rows].find((row) => row.tabIndex === 0) ?? rows[0])?.focus();
    });
  }
  leaveSettings() {
    if (this.state.view === "settings") this.open(this.beforeSettings);
  }
  openSettings(settings: SettingsSection) {
    this.set({ settings });
    this.open("settings");
  }

  saveNow() {
    const { online, state } = this.store.room;
    if (state.unsaved) return this.notify("This browser won’t store your work. Keep the tab open.");
    this.notify(
      online ? "Saved. Wordy saves as you write." : "Saved in this browser. It syncs once online.",
    );
  }

  /** Whichever of the text and the outline changed last, as the shortcut does in the text. */
  undoAnywhere() {
    if (this.editor) this.editor.undo();
    else this.undo();
  }
  redoAnywhere() {
    if (this.editor) this.editor.redo();
    else this.redo();
  }

  undo() {
    this.travelled(this.store.room.canWrite && this.arranging.undo());
  }
  redo() {
    this.travelled(this.store.room.canWrite && this.arranging.redo());
  }
  private travelled(said: string | undefined | false) {
    if (said) this.notify(said);
  }
  undoInText = (text: () => boolean) => this.arranging.undoInText(text, () => this.undo());
  redoInText = (text: () => boolean) => this.arranging.redoInText(text, () => this.redo());

  private did(step: Step, tell = false) {
    this.arranging.add(step);
    if (tell) this.notify(step.redone, true);
    // An older message's Undo would now take back this step.
    else if (this.state.notice?.canUndo) this.set({ notice: undefined });
  }
  private called(id: NodeId): string {
    const { outline } = this.store.snapshot;
    const node = outline.nodes.get(id);
    return `“${node ? fullTitle(outline, node) : this.store.project.node(id)?.title}”`;
  }

  private bin(id: NodeId): boolean {
    const { project } = this.store;
    if (!project.isLive(id)) return false;
    this.closeTabs((tab) => project.isWithin(tab, id));
    project.trashNode(id);
    return true;
  }
  private unbin(id: NodeId, view?: ViewId): boolean {
    const { project } = this.store;
    if (!project.node(id) || project.isLive(id)) return false;
    project.restoreNode(id);
    if (view) this.open(view);
    return true;
  }

  trash(id: NodeId) {
    const { view } = this.state;
    const reopen = !isPage(view) && this.store.project.isWithin(view, id) ? view : undefined;
    const name = this.called(id);
    if (!this.bin(id)) return;
    const [undone, redone] = [`${name} is back.`, `${name} is in the trash.`];
    this.did(
      { undo: () => this.unbin(id, reopen), redo: () => this.bin(id), undone, redone },
      true,
    );
  }
  restore(id: NodeId) {
    const name = this.called(id);
    if (!this.unbin(id)) return;
    const [undone, redone] = [`${name} is in the trash.`, `${name} is back.`];
    this.did({ undo: () => this.bin(id), redo: () => this.unbin(id), undone, redone });
  }
  /** Call once `id` is in the book. Undoing puts it in the trash, so nothing written in it is lost. */
  added(id: NodeId, opens = id) {
    const name = `“${this.store.project.node(id)?.title.trim() || "Untitled scene"}”`;
    const [undone, redone] = [`${name} is in the trash.`, `${name} is back.`];
    this.did({ undo: () => this.bin(id), redo: () => this.unbin(id, opens), undone, redone });
  }
  duplicate(id: NodeId) {
    const copy = this.store.project.duplicateNode(id);
    this.added(copy);
    this.open(copy);
  }

  move(id: NodeId, target: NodeId, where: "before" | "after" | "inside") {
    const { project } = this.store;
    const from = project.spotOf(id);
    project.moveNode(id, target, where);
    const to = project.spotOf(id);
    if (!from || !to || (from.parent === to.parent && from.before === to.before)) return;
    const go = (here: Spot, there: Spot) =>
      project.node(id)?.parent === here.parent && project.moveTo(id, there);
    const name = this.called(id);
    this.did(
      {
        undo: () => go(to, from),
        redo: () => go(from, to),
        undone: `${name} is back where it was.`,
        redone: `Moved ${name}.`,
      },
      true,
    );
  }

  setIncluded(id: NodeId, included: boolean) {
    const { project } = this.store;
    const set = (to: boolean) => {
      if (project.node(id)?.included !== !to) return false;
      project.setIncluded(id, to);
      return true;
    };
    const name = this.called(id);
    const said = (to: boolean) => `${name} is ${to ? "in" : "left out of"} the book.`;
    if (!set(included)) return;
    this.did({
      undo: () => set(!included),
      redo: () => set(included),
      undone: said(!included),
      redone: said(included),
    });
  }

  /** Call once the new title is stored. */
  renamed(id: NodeId, from: string) {
    const { project } = this.store;
    const to = project.node(id)?.title;
    if (to === undefined || to === from) return;
    const known = project.node(id)!.aliases.includes(from);
    const set = (here: string, there: string) => {
      if (project.node(id)?.title !== here) return false;
      project.edit(id, (node) => {
        node.set("title", there);
        // Keeping the old name after a rename adds it to the others.
        if (there === from && !known) node.removeFrom("aliases", from);
      });
      askAfterRename(this, id, here, there);
      return true;
    };
    this.did({
      undo: () => set(to, from),
      redo: () => set(from, to),
      undone: "The old name is back.",
      redone: "The new name is back.",
    });
    askAfterRename(this, id, from, to);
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
    else this.open(this.newChapter(root));
  }
  private newChapter(parent: NodeId, after?: NodeId): NodeId {
    const { project } = this.store;
    const scene = project.createChapter(parent, "New chapter", after);
    this.added(project.node(scene)!.parent!, scene);
    return scene;
  }
  addChapter(parent: NodeId, after?: NodeId) {
    this.openNew(this.newChapter(parent, after));
  }
  addScene(parent: NodeId, after?: NodeId) {
    const scene = this.store.project.createNode(parent, "scene", "", after);
    this.added(scene);
    this.open(scene);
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

  togglePanel() {
    if (isPage(this.state.view)) return;
    prefs.set({ [this.panelPref]: this.state.focus || !prefs.get()[this.panelPref] });
    this.set({ focus: false });
  }

  keepInView(asked: NodeId) {
    const reference = this.opened(asked);
    this.showPanel("sheet");
    this.set({ reference, ownSheet: false });
  }

  notify(text: string, canUndo = false) {
    clearTimeout(this.noticeTimer);
    this.set({ notice: { text, canUndo } });
    this.noticeTimer = setTimeout(() => this.set({ notice: undefined }), canUndo ? 8_000 : 4_000);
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
