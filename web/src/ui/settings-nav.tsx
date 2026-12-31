import type { SettingsSection } from "../app/workspace";
import { useWorkspace, useWorkspaceState } from "./hooks";

export const SETTINGS: Record<SettingsSection, { label: string; about: string }> = {
  account: {
    label: "Account",
    about: "Your Wordy account, the computers linked to it, and syncing this project.",
  },
  export: {
    label: "Export",
    about: "Save your book as Word, ePub or PDF, or back up the whole project.",
  },
  appearance: { label: "Appearance", about: "How the app looks in this browser." },
  text: {
    label: "Text",
    about: "The type on the page you write on. Kept in this browser, like Appearance.",
  },
  project: { label: "Project", about: "This project’s name, and your other projects." },
  shortcuts: { label: "Shortcuts", about: "Every keyboard shortcut." },
  updates: { label: "Updates", about: "New versions of Wordy." },
  advanced: {
    label: "Advanced",
    about: "Your own themes and fonts, and the server Wordy syncs with.",
  },
};

export function SettingsNav() {
  const workspace = useWorkspace();
  const open = useWorkspaceState((state) => state.settings);
  return (
    <ul className="settings-nav">
      {(Object.keys(SETTINGS) as SettingsSection[]).map((section) => (
        <li key={section}>
          <button
            type="button"
            aria-current={section === open ? "page" : undefined}
            onClick={() => workspace.set({ settings: section })}
          >
            {SETTINGS[section].label}
          </button>
        </li>
      ))}
    </ul>
  );
}
