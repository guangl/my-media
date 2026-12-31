import { createFileRoute } from "@tanstack/react-router";
import { Overview } from "../features/overview/Overview";

export const Route = createFileRoute("/")({
  component: OverviewRoute,
  validateSearch: (v: Record<string, unknown>): { inspect?: "tasks" } =>
    v.inspect === "tasks" ? { inspect: "tasks" } : {},
});

function OverviewRoute() {
  const { inspect } = Route.useSearch();
  const navigate = Route.useNavigate();
  return (
    <Overview
      inspecting={inspect === "tasks"}
      onInspect={(open) =>
        void navigate({
          replace: true,
          resetScroll: false,
          search: open ? { inspect: "tasks" } : {},
        })
      }
    />
  );
}
