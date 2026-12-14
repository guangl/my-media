import { createFileRoute } from "@tanstack/react-router";
import { Tasks } from "../features/tasks/Tasks";
import { labels } from "../features/tasks/taskLabels";

export const Route = createFileRoute("/tasks")({
  validateSearch: (v: Record<string, unknown>) => ({
    status: typeof v.status === "string" && Object.hasOwn(labels, v.status) ? v.status : "all",
    id: typeof v.id === "string" ? v.id : "",
  }),
  component: TasksRoute,
});

function TasksRoute() {
  const { status, id } = Route.useSearch();
  const navigate = Route.useNavigate();
  return (
    <Tasks
      status={status}
      id={id}
      onStatusChange={(status) => void navigate({ search: { status, id: "" } })}
    />
  );
}
