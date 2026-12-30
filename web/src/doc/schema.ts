// Mirrors crates/wordy-doc: schema.rs, node.rs and templates.rs. Both apps write the same document.
import type { LoroDoc, TreeID } from "loro-crdt";

export type NodeId = TreeID;

export const SCHEMA_VERSION = 1;

export const SPACES = ["manuscript", "world", "notes"] as const;
export type Space = (typeof SPACES)[number];
export const SPACE_LABELS: Record<Space, string> = {
  manuscript: "Manuscript",
  world: "World",
  notes: "Notes",
};

const KINDS = ["root", "act", "chapter", "scene", "folder", "note", "entity", "trash"] as const;
export type Kind = (typeof KINDS)[number];
export const KIND_LABELS: Record<Kind, string> = {
  root: "Root",
  act: "Act",
  chapter: "Chapter",
  scene: "Scene",
  folder: "Folder",
  note: "Note",
  entity: "Character",
  trash: "Trash",
};

export const STATUSES = ["idea", "draft", "revised", "final"] as const;
export type Status = (typeof STATUSES)[number];
export const STATUS_LABELS: Record<Status, string> = {
  idea: "Idea",
  draft: "Draft",
  revised: "Revised",
  final: "Final",
};

export const BLOCKS = ["p", "h1", "h2", "h3", "quote", "break"] as const;
export type Block = (typeof BLOCKS)[number];

export const HIGHLIGHTS = ["yellow", "green", "blue", "pink", "grey"] as const;

export const hasBody = (kind: Kind) => kind === "scene" || kind === "note" || kind === "entity";
export const isContainer = (kind: Kind) => !hasBody(kind);
export const defaultTitle = (kind: Kind) => `New ${KIND_LABELS[kind]}`;

function parser<T extends string>(values: readonly T[]) {
  return (value: unknown): T | undefined => values.find((known) => known === value);
}
export const parseSpace = parser(SPACES);
export const parseKind = parser(KINDS);
export const parseStatus = parser(STATUSES);
export const parseBlock = parser(BLOCKS);

const EXPANDING = ["bold", "italic", "underline", "strike", "smallcaps", "highlight"];
const FIXED = ["link", "comment", "block", "align"];

export function configureTextStyles(doc: LoroDoc) {
  doc.configTextStyle(
    Object.fromEntries([
      ...EXPANDING.map((key) => [key, { expand: "after" as const }]),
      ...FIXED.map((key) => [key, { expand: "none" as const }]),
    ]),
  );
  doc.configDefaultTextStyle({ expand: "none" });
}

export interface Field {
  key: string;
  label: string;
  multiline: boolean;
}
export interface Template {
  id: string;
  label: string;
  fields: Field[];
}

const line = (key: string, label: string): Field => ({ key, label, multiline: false });
const long = (key: string, label: string): Field => ({ key, label, multiline: true });

const CUSTOM: Template = { id: "custom", label: "Other", fields: [long("notes", "Notes")] };

export const TEMPLATES: Template[] = [
  {
    id: "character",
    label: "Character",
    fields: [
      line("role", "Role"),
      line("pronunciation", "Pronunciation"),
      line("age", "Age"),
      long("physical", "Physical"),
      long("personality", "Personality"),
      long("motivation", "Motivation"),
      long("backstory", "Backstory"),
    ],
  },
  {
    id: "location",
    label: "Place",
    fields: [
      line("type", "Type"),
      line("region", "Region"),
      long("demographics", "Demographics"),
      long("description", "Description"),
      long("history", "History"),
    ],
  },
  {
    id: "culture",
    label: "Culture",
    fields: [
      long("values", "Values"),
      long("customs", "Customs"),
      long("language", "Language"),
      long("history", "History"),
    ],
  },
  {
    id: "system",
    label: "System",
    fields: [long("rules", "Rules"), long("costs", "Costs & limits"), long("origins", "Origins")],
  },
  {
    id: "object",
    label: "Object",
    fields: [
      long("appearance", "Appearance"),
      long("significance", "Significance"),
      line("owner", "Owner"),
    ],
  },
  CUSTOM,
];

/** An entry whose type was never set is a character, as on the desktop. */
export const templateById = (id = "character") =>
  TEMPLATES.find((template) => template.id === id) ?? CUSTOM;
