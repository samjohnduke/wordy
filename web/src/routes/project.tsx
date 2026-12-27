import { ClientOnly } from "../client-only";

export const meta = () => [{ title: "Wordy" }];

const load = () => import("../ui/project.client").then((module) => module.ProjectPage);

export default function ProjectRoute() {
  return <ClientOnly load={load} />;
}
