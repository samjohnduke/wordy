import { index, route, type RouteConfig } from "@react-router/dev/routes";

export default [
  index("routes/projects.tsx"),
  route("p/:projectId/:nodeId?", "routes/project.tsx"),
] satisfies RouteConfig;
