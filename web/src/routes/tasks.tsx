import { Completion } from "../features/tasks/Completion";
import { FilterChips } from "../features/ui/FilterChips";
import { createFileRoute } from "@tanstack/react-router";
import { Tasks } from "../features/tasks/Tasks";
import { labels } from "../features/common/taskLabels";

export const Route = createFileRoute("/tasks")({
  validateSearch: (v: Record<string, unknown>) => ({
    ...(v.page === "completion" ? { page: "completion" } : {}),
    status: typeof v.status === "string" && Object.hasOwn(labels, v.status) ? v.status : "all",
    id: typeof v.id === "string" ? v.id : "",
  }),
  component: TasksRoute,
});

function TasksRoute() {
  const { status, id, page } = Route.useSearch();
  const navigate = Route.useNavigate();
  return (
    <main className="tasks">
      {!id && (
        <div className="taskTabs">
          <FilterChips
            label="任务页面"
            options={[
              { value: "progress", label: "任务进度" },
              { value: "completion", label: "信息补全" },
            ]}
            value={page ?? "progress"}
            onChange={(target) =>
              void navigate({
                search: {
                  status,
                  id: "",
                  ...(target === "completion" ? { page: "completion" } : {}),
                },
              })
            }
          />
        </div>
      )}
      {page && !id ? (
        <Completion />
      ) : (
        <Tasks
          status={status}
          id={id}
          onStatusChange={(status) => void navigate({ search: { status, id: "" } })}
        />
      )}
    </main>
  );
}
