import type { ComponentType } from "react";
import type { SettingsSection } from "../app/workspace";
import { useWorkspace, useWorkspaceState } from "./hooks";
import { AccountSettings } from "./settings-account";
import { ExportSettings } from "./settings-export";
import { AdvancedSettings, AppearanceSettings, TextSettings } from "./settings-look";
import { SETTINGS, SettingsNav } from "./settings-nav";
import { ProjectSettings, UpdateSettings } from "./settings-project";
import { Shortcuts } from "./settings-shortcuts";

const PAGES: Record<SettingsSection, ComponentType> = {
  account: AccountSettings,
  export: ExportSettings,
  appearance: AppearanceSettings,
  text: TextSettings,
  project: ProjectSettings,
  shortcuts: Shortcuts,
  updates: UpdateSettings,
  advanced: AdvancedSettings,
};

export function Settings() {
  const workspace = useWorkspace();
  const section = useWorkspaceState((state) => state.settings);
  const { label, about } = SETTINGS[section];
  const Page = PAGES[section];
  return (
    <div className="page-scroll" key={section}>
      <div className="settings">
        <SettingsNav />
        <header>
          <h1>{label}</h1>
          <button type="button" className="button" onClick={() => workspace.leaveSettings()}>
            Back to the project
          </button>
          <p className="quiet">{about}</p>
        </header>
        <Page />
      </div>
    </div>
  );
}
