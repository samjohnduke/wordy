import { defineConfig, triggers } from "cf/config";

export default defineConfig({
  worker: {
    name: "wordy-web",
    compatibilityDate: "2026-12-27",
    compatibilityFlags: ["nodejs_compat"],
    entrypoint: "./workers/app.ts",
    observability: { enabled: true, traces: { enabled: true } },
    // The site holds the rest of this hostname, so the two share its cookies.
    triggers: [triggers.fetch({ pattern: "wordy.samduke.dev/app*", zone: "samduke.dev" })],
  },
});
