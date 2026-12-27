import { ClientOnly } from "../client-only";

export const meta = () => [{ title: "Your projects · Wordy" }];

const load = () => import("../ui/projects.client").then((module) => module.Projects);

export default function ProjectsRoute() {
  return <ClientOnly load={load} />;
}
